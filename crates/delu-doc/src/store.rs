//! On-disk library (FORMAT 5): the folders on disk are the library's folders
//! and each document is a file named after its title (`工作/周报.xml`,
//! `随手记.md`). What the files cannot say (pinned, order …) is kept per
//! device in `.delu/library/meta/` (`meta.rs`; `.delu/library/index.json` in FORMAT 4), a
//! cache that can be lost; state that
//! belongs to this computer only (recently opened, window sizes, 本机文件)
//! is kept outside the library.

use crate::docxml;
use crate::model::Document;
use crate::time::now;
use crate::vfs::{KindExt as _, PathExt as _};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use web_time::UNIX_EPOCH;
#[path = "file_history.rs"]
mod file_history;
pub use file_history::{FileChanges, FileDelta, FileState};
#[path = "layout.rs"]
mod layout;
pub(crate) use layout::name_is_title as layout_name_is_title;
pub(crate) use layout::says_less_than_title;
pub use layout::{
    file_link, file_name_for, is_untitled, local_name_for, name_holds, relative, resolve,
};
#[path = "shape.rs"]
mod shape;
use layout::{base_name, join_rel, parent_rel, stem_of};
pub use shape::FolderShape;
#[path = "meta.rs"]
mod meta;
#[path = "migrate.rs"]
mod migrate;
pub use meta::{Device, DeviceInfo, device, device_file, set_device_name};
pub use migrate::{
    ConsentReason, DeviceHint, MigrationReport, MigrationState, RestoreReport, SyncService,
    set_ubiquity_probe, sync_of,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Meta {
    /// A folder, by its name on disk.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// Its place at the top level; `root_order` on disk (the name from before there were several top-level folders).
    #[serde(
        default,
        rename = "root_order",
        skip_serializing_if = "Option::is_none"
    )]
    pub top_order: Option<u64>,
    pub created: u64,
    pub modified: u64,
    #[serde(default)]
    pub pinned: bool,
    /// Its place in 置顶, a fractional index across every top-level folder (`pins`);
    /// `None` for a pin from before there was one (or another build's), placed by `pinned_at`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin_order: Option<String>,
    /// When a pin without `pin_order` was made (ms): the stamp of its `pinned`, or an older
    /// build's 收藏时间. Read, never written.
    #[serde(skip)]
    pub pinned_at: u64,
    /// Last time the document was opened, for 最近访问 (this computer only).
    #[serde(default)]
    pub opened: u64,
    /// 页宽设置, remembered per document.
    #[serde(default, skip_serializing_if = "PageWidth::is_standard")]
    pub width: PageWidth,
    /// Catalogue visibility is remembered independently of document headings.
    #[serde(default = "catalogue_closed_default")]
    pub catalogue_closed: bool,
    /// The folder it is in (its id); follows from where the file is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Position among its siblings (milliseconds of the last move); 0 falls
    /// back to `created`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub order: u64,
    /// 收藏时间 of older builds (0: none), read but never written: `take_star`
    /// turns it into `pinned` as it is read, 收藏 being 置顶 now.
    #[serde(default, skip_serializing)]
    pub starred: u64,
    /// 阅读模式, remembered per document like the page width.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reading: bool,
    /// The 文档信息 row under the title.
    #[serde(default, skip_serializing_if = "InfoRow::is_default")]
    pub info: InfoRow,
    /// A folder emptied here (what was in it moved or deleted in Delupad): shown
    /// while empty, as one made here is, and as the Finder shows it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub kept: bool,
    /// A Markdown file's table column widths, which its pipe tables cannot hold: one list per
    /// table in reading order, empty for one at the widths the file gives it
    /// (`markdown::table_widths`); a table whose columns changed since gets its own back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub table_widths: Vec<Vec<f32>>,
    /// A Markdown file, edited as Markdown.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub markdown: bool,
    /// 本机文件: a Markdown file opened where it is, outside the library.
    /// The library never moves, trashes or deletes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The title of a Markdown file in the library: its file name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Where it is in the library, `/`-separated (empty for a 本机文件). In
    /// the 回收站: where it was.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub rel: String,
    /// What the file holds; follows from its extension like `markdown`.
    #[serde(default, skip_serializing_if = "DocKind::is_doc")]
    pub kind: DocKind,
}

impl Meta {
    /// 本机文件: outside the library's tree.
    pub fn local(&self) -> bool {
        self.path.is_some()
    }
    /// A 本机文件 that is a page's attachment (`.assets/files/…` of a library), opened in a
    /// window of its own: kept out of 本机文件 and 最近浏览, and never renamed after its
    /// title, so the page's card keeps finding it.
    pub fn attachment(&self) -> bool {
        self.path
            .as_deref()
            .is_some_and(|p| Path::new(p).components().any(|c| c.as_os_str() == ASSETS))
    }
    /// Titled by its file name, not by a title inside it: Markdown and
    /// everything that is not a document.
    pub fn named_by_file(&self) -> bool {
        self.markdown || !self.kind.is_doc()
    }
    /// An older build's 收藏 is 置顶 (the maintainer, 2026-11-26): the next
    /// write says `pinned` and drops `starred`, so taking it again changes nothing.
    pub(crate) fn take_star(&mut self) {
        if self.starred > 0 {
            if !self.pinned {
                self.pinned_at = self.starred;
            }
            self.pinned = true;
            self.starred = 0;
        }
    }
}

/// What a library file holds. Whatever is not a document still lives in the
/// tree like one (index, folders, moves, 回收站); it has its own file format
/// and editor. The kind follows from the extension, the one place below.
#[derive(Default, Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum DocKind {
    /// A page (DocxXML or Markdown). Any other tag, such as the retired `table` of an older
    /// index, reads as this: the file is then judged by its name like any other.
    #[default]
    #[serde(other)]
    Doc,
}

impl DocKind {
    pub fn is_doc(&self) -> bool {
        *self == DocKind::Doc
    }

    /// The file extension (a document's is `md` when it is Markdown).
    pub fn ext(self, markdown: bool) -> &'static str {
        match self {
            DocKind::Doc => {
                if markdown {
                    "md"
                } else {
                    "xml"
                }
            }
        }
    }

    /// A library file's kind and whether it is Markdown, by its name, in any
    /// case (`shown::LIBRARY_FILES`). `None`: not a library file (older builds
    /// skip files of other kinds the same way). By name only: `shown::ours` looks inside.
    pub fn of_name(name: &str) -> Option<(DocKind, bool)> {
        crate::shown::kind_of_name(name)
    }
}

fn catalogue_closed_default() -> bool {
    true
}

impl Default for Meta {
    fn default() -> Self {
        Self {
            folder: None,
            top_order: None,
            created: 0,
            modified: 0,
            pinned: false,
            pin_order: None,
            pinned_at: 0,
            opened: 0,
            width: PageWidth::default(),
            catalogue_closed: true,
            parent: None,
            order: 0,
            starred: 0,
            reading: false,
            info: InfoRow::default(),
            kept: false,
            table_widths: vec![],
            markdown: false,
            path: None,
            name: None,
            rel: String::new(),
            kind: DocKind::Doc,
        }
    }
}

/// The 文档信息 row under the title: which items it shows (选择要展示的文档信息)
/// and whether it is hidden altogether (隐藏文档信息).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InfoRow {
    pub hidden: bool,
    pub created: bool,
    pub modified: bool,
}

impl Default for InfoRow {
    fn default() -> Self {
        InfoRow {
            hidden: false,
            created: false,
            modified: true,
        }
    }
}

impl InfoRow {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

impl Meta {
    /// Where a page or folder sits among its siblings: the sidebar's order, the
    /// numbers a drop writes and a folder page's manual order all use it. Those never
    /// placed by hand come first, the newest made on top, so an edit moves nothing;
    /// then the placed ones in their order (one number twice: the latest changed
    /// first). Callers break remaining ties by id.
    pub fn place(&self) -> (bool, u64, std::cmp::Reverse<u64>) {
        let placed = if self.parent.is_none() {
            self.top_order.unwrap_or(0)
        } else {
            self.order
        };
        let recent = if placed > 0 {
            self.modified
        } else {
            self.created
        };
        (placed > 0, placed, std::cmp::Reverse(recent))
    }
}

/// Three page widths: 默认 (820px column), 较宽 (1020px), 全宽.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PageWidth {
    #[default]
    Standard,
    Wide,
    Full,
}

impl PageWidth {
    fn is_standard(&self) -> bool {
        *self == PageWidth::Standard
    }

    /// Max width of the content column; `None` fills the page.
    pub fn max(self) -> Option<f32> {
        match self {
            PageWidth::Standard => Some(820.),
            PageWidth::Wide => Some(1020.),
            PageWidth::Full => None,
        }
    }
}

/// A top-level folder's own look (W21): its document theme and font, its themes
/// folder beside them. A field left out falls back to the top-level folder's
/// preferences of builds before top-level folders, then to the built-in default. Kept
/// behind `Store::look_at` so FORMAT 5 can store it per device.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FolderLook {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feishu: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc_family: Option<String>,
    /// 正文字号 ("" is the theme's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc_size: Option<String>,
}

/// Window-level UI state: `.delu/library/settings.json`, except the window sizes,
/// which belong to this computer.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Settings {
    /// The top-level folder's look (`Store::look_at`), kept through other writes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<FolderLook>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quick_note_size: Option<[f32; 2]>,
    /// Dragged sidebar width; `None` is the default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar_width: Option<f32>,
    /// Dragged Connections panel width; `None` is the default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connections_width: Option<f32>,
    /// Folder pages: list instead of grid, and the sort order ("visited" …); `home_*` on disk.
    #[serde(
        default,
        rename = "home_list",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub page_list: bool,
    #[serde(default, rename = "home_sort", skip_serializing_if = "Option::is_none")]
    pub page_sort: Option<String>,
    /// 升序 / 降序 for `page_sort`; absent in settings from before it existed.
    #[serde(
        default,
        rename = "home_sort_dir",
        skip_serializing_if = "Option::is_none"
    )]
    pub page_sort_dir: Option<String>,
    #[serde(default, rename = "home_folders_first")]
    pub page_folders_first: bool,
    /// Main window size, remembered like the quick note window's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_size: Option<[f32; 2]>,
    /// Main window position and the display it was on, so reopening returns
    /// to the same spot. The origin is in that display's top-left coordinates,
    /// and the display is named by its UUID — the one identifier that survives
    /// a restart; a display that is gone makes the window re-centre.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_origin: Option<[f32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_display: Option<String>,
    /// 阅读位置: the list offset each document was left at, so switching back
    /// returns to the same place. Kept out of `index.json`: it is window
    /// state, not document metadata.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub scroll_top: HashMap<String, [f32; 2]>,
    /// 版本历史: snapshots kept per document (1–30). None is the default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history_limit: Option<u32>,
    /// 回收站's 自动删除: days a deleted page waits (1–`TRASH_DAYS`). None is `TRASH_DAYS`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trash_days: Option<u32>,
}

impl Settings {
    pub fn history_limit(&self) -> u32 {
        crate::versions::clamp_limit(self.history_limit.unwrap_or(crate::versions::DEFAULT_LIMIT))
    }
    pub fn set_history_limit(&mut self, n: u32) {
        self.history_limit = Some(crate::versions::clamp_limit(n));
    }
    /// No longer than `TRASH_DAYS`: devices forget a purged page's record after that many days (meta.rs).
    pub fn trash_days(&self) -> u64 {
        self.trash_days
            .map_or(TRASH_DAYS, |d| (d as u64).clamp(1, TRASH_DAYS))
    }
    pub fn set_trash_days(&mut self, n: u64) {
        self.trash_days =
            (n.clamp(1, TRASH_DAYS) != TRASH_DAYS).then_some(n.clamp(1, TRASH_DAYS) as u32);
    }
}

/// The lines of a `.delu/folder-order` with the notes of `moved` ((old rel, old title, new rel))
/// and the folders of `dirs` ((old rel, new rel)) named as they are now, each line keeping its
/// `- ` (hidden) or ` +` (open) mark, its `/*` and its `.md` or not; a folder's line is
/// rewritten in place, so it keeps its position, and so are the lines under it. Whether anything
/// changed. Comments and unknown lines stay as they are.
pub(crate) fn rewrite_folder_order(
    text: &str,
    moved: &[(String, String, String)],
    dirs: &[(String, String)],
) -> (String, bool) {
    let mut changed = false;
    let mut out: Vec<String> = text
        .lines()
        .map(|line| {
            let t = line.trim();
            if t.is_empty() || t.starts_with('#') {
                return line.to_string();
            }
            let (pre, rest) = t.strip_prefix("- ").map_or(("", t), |r| ("- ", r));
            let (name, post) = rest.strip_suffix(" +").map_or((rest, ""), |r| (r, " +"));
            for (rel, title, to) in moved {
                let bare = rel.strip_suffix(".md").unwrap_or(rel);
                let new = if name.eq_ignore_ascii_case(rel) {
                    to.clone()
                } else if name.eq_ignore_ascii_case(bare) {
                    to.strip_suffix(".md").unwrap_or(to).to_string()
                } else if !title.is_empty() && name.eq_ignore_ascii_case(title) {
                    // by title: the new title is the new file's name
                    let stem = to.rsplit('/').next().unwrap_or(to);
                    stem.rsplit_once('.').map_or(stem, |s| s.0).to_string()
                } else {
                    continue;
                };
                changed = true;
                return format!("{pre}{new}{post}");
            }
            for (old, to) in dirs {
                let new = if name.eq_ignore_ascii_case(old) {
                    to.clone()
                } else if let Some(rest) = name
                    .get(old.len()..)
                    .filter(|r| r.starts_with('/'))
                    .filter(|_| name[..old.len()].eq_ignore_ascii_case(old))
                {
                    format!("{to}{rest}")
                } else {
                    continue;
                };
                changed = true;
                return format!("{pre}{new}{post}");
            }
            line.to_string()
        })
        .collect();
    if text.ends_with('\n') {
        out.push(String::new());
    }
    // A file written with Windows line endings keeps them (C04-16).
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    (out.join(eol), changed)
}

/// A document in the 回收站, as kept in `.delu/library/trash/index.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Trashed {
    pub meta: Meta,
    pub deleted: u64,
    /// The page whose deletion took this one along (`None`: deleted itself).
    /// Such pages are listed, restored and purged with that page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
}

/// A row of the 回收站 page: a deleted page and how many went with it.
#[derive(Clone, Debug)]
pub struct TrashEntry {
    pub id: String,
    pub title: String,
    pub icon: Option<String>,
    pub deleted: u64,
    /// Where it was: its parent page, `None` for the top of 我的文档库.
    pub parent: Option<String>,
    /// What it was (folder, Markdown, 画板…), for its row's icon.
    pub meta: Meta,
    /// The key of the top-level folder whose Trash holds it.
    pub top: String,
}

impl TrashEntry {
    /// What names this row above its library: two folders' Trash can each hold one under its id.
    #[must_use]
    pub fn key(&self) -> EntryKey {
        EntryKey::new(&self.top, &self.id)
    }
}

/// The 回收站 is emptied after 30 days.
pub const TRASH_DAYS: u64 = 30;

/// The part of a file's front matter a person wrote: LF line ends, without Delupad's own
/// `delu-id:` and `delu-title:`; empty when nothing else is left. What a
/// [`TypedFront`](crate::model::TypedFront) is made of.
pub fn own_front(front: &str) -> String {
    let own = ["delu-id", "delu-title"]
        .iter()
        .fold(front.replace("\r\n", "\n"), |f, key| {
            delu_md::frontmatter_remove(&f, key)
        });
    if own.trim().is_empty() {
        String::new()
    } else {
        own
    }
}

/// The front matter to write where `typed` applies to what the file holds (`front`), Delupad's
/// `delu-id:` kept; None: the file keeps its own (it says so already, or another writer's is there).
fn typed_front(front: &str, typed: &crate::model::TypedFront, crlf: bool) -> Option<String> {
    let unix = front.replace("\r\n", "\n");
    let own = own_front(front);
    let (own, now) = (own.trim_end(), typed.now.trim_end());
    if own == now || !(own.is_empty() || own == typed.was.trim_end()) {
        return None;
    }
    let mut new = typed.now.clone();
    if let delu_md::KeyValue::Scalar(id) = delu_md::frontmatter_key(&unix, "delu-id") {
        if new.is_empty() {
            new = "---\n---\n".into();
        }
        new = delu_md::frontmatter_set(&new, "delu-id", &id);
    }
    Some(if crlf { new.replace('\n', "\r\n") } else { new })
}

/// Where the pictures and files of a Markdown note are written for, when it leaves as text
/// (`Store::export_markdown`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leaves<'a> {
    /// As the note's own file writes them: relative to its folder.
    Same,
    /// 所有内容: copied beside `dir/<stem>.md`, into `<stem>.assets/`.
    Beside { dir: &'a Path, stem: &'a str },
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub id: String,
    pub meta: Meta,
    pub title: String,
    /// 文档图标 emoji.
    pub icon: Option<String>,
    /// Plain text body, used for search and the list snippet.
    pub body: std::sync::Arc<str>,
    /// Its 日期提醒, for the system notifications.
    pub reminders: Vec<crate::model::InlineReminder>,
    /// Its @文档 mentions, for the 反向引用 of the documents they point at.
    pub links: Vec<crate::model::DocLink>,
    /// A folder's 正文 (#357): the document of the folder's own name inside
    /// it (`方案/方案.xml`), shown as a document with child pages.
    pub note: Option<String>,
    /// The top-level folder it is in (`top_folders::TopFolder::key`); empty from a lone `Store`.
    pub top: String,
}

impl Entry {
    /// What names this entry above its library: two folders can each hold one under its id.
    #[must_use]
    pub fn key(&self) -> EntryKey {
        EntryKey::new(&self.top, &self.id)
    }
}

/// A note or a subfolder as everything above one library names it: its top-level folder and
/// its id there. An id alone is unique only within one folder.
///
/// ```
/// let key = delu_doc::store::EntryKey::new("folder", "note");
/// assert_eq!((key.folder(), key.id()), ("folder", "note"));
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EntryKey {
    /// Shared: a key is copied into every row set and history entry.
    folder: std::sync::Arc<str>,
    id: String,
}

impl EntryKey {
    /// The entry `id` of the top-level folder `folder`.
    #[must_use]
    pub fn new(folder: &str, id: &str) -> Self {
        Self {
            folder: folder.into(),
            id: id.to_string(),
        }
    }
    /// The key of the top-level folder.
    #[must_use]
    pub fn folder(&self) -> &str {
        &self.folder
    }
    /// The id within that folder.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }
}

/// A move inside one folder, worked out (`Store::plan_relocate`) and not yet made.
struct Moving {
    /// The links to follow once it is made.
    job: relink::Rewrite,
    /// Where every entry that goes ends up, by id.
    new_rel: HashMap<String, String>,
    /// Each moved folder (its path and a `/`), and where it goes.
    dirs: Vec<(String, String)>,
    /// What the folder order names: the files (path, title, new path) and the folders.
    named: Vec<(String, String, String)>,
    named_dirs: Vec<(String, String)>,
    /// The folders something leaves.
    left: Vec<String>,
}

pub struct Store {
    file_changes: Vec<std::sync::Weak<std::sync::Mutex<Vec<FileDelta>>>>,
    loaded: std::cell::RefCell<HashMap<String, String>>,
    /// Each note's text as its editor opened it. A save takes from it the spacing of two
    /// blocks the file no longer has side by side (cut, saved, then brought back by Undo).
    opened: std::cell::RefCell<HashMap<String, String>>,
    /// Where each `loaded` text came from, when not read as the editor opened: `true` this
    /// library wrote it (a save), `false` taken in from outside (`refresh_external`). A save
    /// over any text but its own keeps it as a version whatever the interval, and so does
    /// leaving the document (`forget_loaded`): the text on disk is never only there (#488).
    written: std::cell::RefCell<HashMap<String, bool>>,
    /// The `title:` value this library put in a Markdown page's front matter (what its file name
    /// could not hold), until the rename that follows the title has caught up with it: the key
    /// is Delu's, and goes again if the title is taken back before then.
    titled: std::cell::RefCell<HashMap<String, String>>,
    /// Library images and attachments copied beside each 本机文件 this
    /// session, so autosaves reuse the copy instead of making another.
    copied: std::cell::RefCell<HashMap<String, HashMap<PathBuf, String>>>,
    /// What `list` parsed from each file, kept while its mtime and size stay
    /// the same: re-reading every document on each window activation stalled
    /// the main thread for seconds on big or iCloud-evicted libraries.
    parsed: ParsedMap,
    /// Files the last list (or an open) refused as non-UTF-8, by `rel`, with the stamp they
    /// were read at: an unchanged refused file is not read again. Bounded by the files in
    /// the library; cleared as they go or become UTF-8.
    not_utf8: HashMap<
        String,
        (
            Option<(web_time::SystemTime, u64)>,
            crate::not_utf8::NotUtf8File,
        ),
    >,
    /// `not_utf8` sorted by path, [`Self::not_utf8`]'s slice; built again only when it changed.
    not_utf8_list: Vec<crate::not_utf8::NotUtf8File>,
    /// Note ids reserved in memory (by an open check or comment) for notes
    /// whose files carry no `delu-id:` yet, by ENTRY id (the document's id
    /// in the index): a rename in this top keeps the reservation, and a
    /// move records it so settle can follow the note by id.
    pub(crate) reserved_ids: HashMap<String, String>,
    /// Per note id, the (end top, source length, source mtime) last settled
    /// from this top (derived data, may be lost): an unchanged source log
    /// whose note still ends in the same top costs no read of the target.
    pub(crate) settled_lens: HashMap<String, (PathBuf, u64, String)>,
    /// Each log's recorded home (id → note path in this top), scanned at
    /// open: a note counts as its id's carrier here through its home
    /// even when its file carries no `delu-id:` line.
    pub(crate) log_homes: HashMap<String, String>,
    /// Telling quotes per log (up to three), scanned with the homes:
    /// quote evidence for carrier checks.
    pub(crate) log_quotes: HashMap<String, Vec<String>>,
    /// The bridge's evidence index as read at open (`.delu/identity.jsonl`):
    /// file identity + text fingerprint per id.
    pub(crate) evidence: HashMap<String, delu_annot::EvidenceRecord>,
    /// `not_utf8_list` no longer matches `not_utf8`.
    not_utf8_due: bool,
    /// `.xml` files looked inside (`shown::ours`) this session, by path:
    /// ours (`None`), or not as the file was then (its time and size).
    checked: HashMap<String, Option<(web_time::SystemTime, u64)>>,
    /// Stamps of files this store itself last wrote (by path): an outside
    /// change is one whose stamp no longer matches, distinguishable from
    /// our own saves without reading the file.
    written_stamp: std::cell::RefCell<HashMap<PathBuf, (web_time::SystemTime, u64)>>,
    /// Each listed page's and folder's file as `list` last found it or this library last wrote
    /// it, by id (`file_ids`): a file renamed or moved outside this library (in the Finder, or
    /// through a top-level folder nested in or holding this one) is known by it where it turns
    /// up, and keeps its id. Kept in `.delu/library/local/<device>/files.json`, so also after a restart.
    inodes: BTreeMap<String, crate::file_ids::Seen>,
    /// `inodes` changed since it was written.
    inodes_due: std::cell::Cell<bool>,
    /// `writes`.
    writes: std::cell::Cell<u64>,
    top_dir: PathBuf,
    /// Every document and folder by its id. Ids are handed out per library
    /// and remembered in `.delu/library/index.json`, but nothing in a file refers
    /// to them: links are relative paths.
    index: HashMap<String, Meta>,
    /// Index entries for files this build does not know (a newer build's
    /// document kinds), written back unchanged so their ids and settings
    /// survive this build's writes (an older build dropped 画板 this way).
    foreign: DiskIndex,
    trash: HashMap<String, Trashed>,
    /// The old layout (FORMAT 3: `docs/<id>.xml`, folders only in the index,
    /// the app's files at the top), kept until the user agrees to the move.
    flat: bool,
    /// Problems found while opening the library (a damaged index recovered
    /// from its backup …), for the window to tell the user once.
    pub warnings: Vec<String>,
    batch: Batch,
    /// 最近打开 and 阅读位置 not yet on disk, see [`Self::flush_view_state`].
    view: std::cell::RefCell<PendingView>,
    /// FORMAT 5: the index is every device's `meta/` file merged, not `index.json`.
    v5: bool,
    /// The device this store writes as.
    me: Device,
    /// The latest stamp given or seen (`meta::stamp`).
    clock: std::cell::Cell<u64>,
    /// What the index was when last read or written, by id: a write stamps
    /// only what changed since, so another device's newer value read in
    /// between is not overwritten with an old one.
    seen: std::cell::RefCell<HashMap<String, BTreeMap<String, serde_json::Value>>>,
    /// Every device's file as last read or written.
    merged: std::cell::RefCell<meta::Merged>,
    /// What this computer's data about the library is named by: its
    /// folder key, else `library_key` of its path.
    key: String,
    /// New pages in a folder get a hand-order number (手动排序). The window
    /// turns it off under 自动排序, so sorting never rewrites what the user
    /// arranged by hand; the core never reads the window's sort setting.
    place_by_hand: bool,
    /// FORMAT 6: the 回收站 and the hand order live in the device files too.
    v6: bool,
    /// FORMAT 6: the 回收站 records as last read or written, by id.
    seen_trash: std::cell::RefCell<HashMap<String, serde_json::Value>>,
    /// Ids of files found with no record, until theirs is written: the times read off such a
    /// file are stamped `meta::FOUND`.
    found: std::cell::RefCell<HashSet<String>>,
    /// Pages leaving the 回收站 for good: written as `purged`, not restored.
    purging: std::cell::RefCell<HashSet<String>>,
    /// FORMAT 5: the library as `load_meta` last took it in or `save_meta`
    /// last wrote it (`None`: since then not known).
    synced: std::cell::RefCell<Option<Synced>>,
    /// `save_editor_naming_later` while it saves: whether the title asks for
    /// another file name, which it leaves to `follow_name` (`None`: every
    /// other save follows the title itself).
    name_later: std::cell::Cell<Option<bool>>,
    /// FORMAT 6: where this computer saw each page's file (`meta::Here`).
    here: meta::Here,
    /// FORMAT 6: the day's clean-up (`clean_meta`) is due: `Some(false)`
    /// until the first `list` is done, so it is not on the way to the first
    /// frame; `Some(true)` then, and the next `list` does it.
    clean_due: Option<bool>,
    /// The save queues of this library's files, shared with its writers (`save_order`).
    gates: save_order::Gates,
    /// A writer made by `save_writer`: the save it was made for and its place in the file's queue.
    save_job: Option<save_order::Job>,
    /// The latest rewrites of links a rename or move made, shared with this library's writers: undoing
    /// the move gives those files back as they were (`relink::Ledger`).
    ledger: relink::Ledger,
    /// Links a move rewrote in a note an editor holds (by id), until the editor has followed them
    /// (`follow_relinks`); a save of the editor writes them too (`save_editor`). Shared with this
    /// library's writers: the move may have been made by one.
    relinked: relink::Pending,
    /// The links the moves of one gesture left to follow, as one move, for the end of it
    /// (`deferring`).
    rewrites: Option<relink::Rewrite>,
    /// One move's links follow at a time, across this library's copies.
    relink_turn: relink::Sequence,
    /// A gesture that takes the library's lock itself (`deferred`) leaves the links of what it moves to
    /// follow after the lock is let go: a file at a time, each under a lock of its own.
    deferring: bool,
    /// A writer that holds only what saving one page reads (`save_writer`): it never writes the
    /// maps it left out (the files of `inodes`).
    slim: bool,
    /// 收藏时间 by id from the FORMAT 4 index it was upgraded from (`index.json.v4`), read once (`date_pins`).
    v4_stars: std::cell::OnceCell<HashMap<String, u64>>,
}

/// What `load_meta` would take in again is already in memory while no device
/// file has been read again since (`meta::Merged::read`), this computer's
/// file is as it was, and the index, the entries kept for others and the
/// 回收站 are as they were: every change is written through, so nothing was
/// written meanwhile. Reading 15,000 entries again costs about 40 ms.
struct Synced {
    read: u64,
    local: Option<meta::Seen>,
    index: HashMap<String, Meta>,
    foreign: DiskIndex,
    trash: HashMap<String, Trashed>,
    /// Read, not written, since: `seen` is what the files said, which the
    /// index need not say back field for field, so the next write compares all.
    whole: bool,
    /// Entries `list` left out because their files are not here (yet): the
    /// disk is memory plus these while none of their files has arrived.
    absent: HashSet<String>,
}

/// What switching documents remembers in memory only: each write of it is an
/// atomic write with two full fsyncs (about 8 ms on an idle SSD, past 100 ms
/// when the disk is busy), and it used to happen on every switch (#324).
#[derive(Default)]
struct PendingView {
    opened: HashMap<String, u64>,
    scroll: HashMap<String, Option<(usize, f32)>>,
}

impl Drop for Store {
    fn drop(&mut self) {
        let _ = self.flush_view_state();
    }
}

/// How far a `list_with` on another thread has got: documents gone through
/// of all it found (0 until the folders are scanned). Several libraries
/// listed one after another add up.
#[derive(Default)]
pub struct ListProgress {
    pub done: std::sync::atomic::AtomicUsize,
    pub total: std::sync::atomic::AtomicUsize,
}

/// The parts of an `Entry` that come from the document file.
#[derive(Clone, Default)]
struct Parsed {
    title: String,
    /// The note's `delu-id:` as parsed from its frontmatter: what the
    /// index holds of identity, so repair triggers need no file reads.
    delu_id: Option<String>,
    /// Fingerprint of the file's text (`delu-id:` lines removed): the
    /// text evidence that this file is the note a log's home names,
    /// computed at parse so settle needs no file reads.
    fingerprint: String,
    icon: Option<String>,
    body: std::sync::Arc<str>,
    reminders: Vec<crate::model::InlineReminder>,
    links: Vec<crate::model::DocLink>,
    /// Plain links to files, as written (`layout::file_link`), and the pictures and attachments
    /// a move can break, as paths from the file (`Store::file_refs`): what a move may have to rewrite.
    files: Vec<String>,
    /// The pages the `[[…]]` links in a Markdown file's front matter name, as written (a document has no
    /// place for front matter, so `files` has none of them): a move rewrites those too.
    front: Vec<String>,
}

/// What a link in a note names ([`Store::note_links`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Named {
    /// A file, as a whole path.
    File(PathBuf),
    /// The page a `[[…]]` link names.
    Page(String),
}

/// A file's modified time and size: what an entry of `ParsedMap` is kept by.
type Stamp = (web_time::SystemTime, u64);

/// What `list` parsed from each file (`Store::parsed`), and the one way to read it: an entry is given
/// only for the stamp the file has now (`get`), so a note rewritten by a copy of the library, by a sync
/// or by another program is never read as it was. The rest of the API only puts entries in, takes them
/// out, moves them between copies, or lists them for the cache file (read back through `get` too).
#[derive(Clone, Default)]
struct ParsedMap {
    entries: HashMap<String, (web_time::SystemTime, u64, Parsed)>,
    /// What a note's links name as last written, for one whose entry a write of ours dropped
    /// (`written`, `stale`), with the number of that write. Never beside an entry.
    written: HashMap<String, (u64, LinkNames)>,
    /// Changes whenever any note's link names do (`Store::links_stamp`).
    stamp: u64,
    /// The number at which this map was copied from another (`copy`): a write numbered after
    /// it is one the other has not seen, or one made here since.
    copied: u64,
}

/// A note's `Parsed::files` and `Parsed::front`.
type LinkNames = (Vec<String>, Vec<String>);

/// A number no other change of any library's link names has had.
fn next_links_stamp() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl ParsedMap {
    /// `id`'s entry, when it was parsed from a file stamped `now`.
    fn get(&self, id: &str, now: Option<Stamp>) -> Option<&Parsed> {
        let (modified, len, parsed) = self.entries.get(id)?;
        (now == Some((*modified, *len))).then_some(parsed)
    }

    /// Every entry whatever its file says now (`Store::listed_note_ids`).
    fn iter(&self) -> impl Iterator<Item = (&str, &Parsed)> {
        self.entries
            .iter()
            .map(|(id, (_, _, parsed))| (id.as_str(), parsed))
    }

    /// `id`'s entry whatever its file says now: for picking candidates only
    /// (`Store::may_carry_note_id`).
    fn listed(&self, id: &str) -> Option<&Parsed> {
        self.entries.get(id).map(|(_, _, parsed)| parsed)
    }

    /// `id`'s link names as they stand, from its entry or its last write.
    fn names(&self, id: &str) -> (&[String], &[String]) {
        match (self.entries.get(id), self.written.get(id)) {
            (Some((_, _, p)), _) => (&p.files, &p.front),
            (None, Some((_, (files, front)))) => (files, front),
            (None, None) => (&[], &[]),
        }
    }

    /// Every note's link names (`Store::note_links`).
    fn all_names(&self) -> impl Iterator<Item = (&str, &[String], &[String])> {
        let read = self.iter().map(|(id, p)| (id, &p.files[..], &p.front[..]));
        let written = self.written.iter();
        read.chain(written.map(|(id, (_, (files, front)))| (id.as_str(), &files[..], &front[..])))
    }

    fn changed_from(&mut self, id: &str, files: &[String], front: &[String]) {
        if self.names(id) != (files, front) {
            self.stamp = next_links_stamp();
        }
    }

    fn insert(&mut self, id: String, (modified, len): Stamp, parsed: Parsed) {
        self.changed_from(&id, &parsed.files, &parsed.front);
        self.written.remove(&id);
        self.entries.insert(id, (modified, len, parsed));
    }

    /// `id` was written by us with links naming `names`: its entry goes, to be read again.
    fn written(&mut self, id: &str, (files, front): LinkNames) {
        self.changed_from(id, &files, &front);
        self.entries.remove(id);
        self.written
            .insert(id.to_owned(), (next_links_stamp(), (files, front)));
    }

    /// `id` was written by us with its links as they were: its entry goes, to be read again.
    fn stale(&mut self, id: &str) {
        if let Some((_, _, p)) = self.entries.remove(id) {
            let names = (p.files, p.front);
            self.written
                .insert(id.to_owned(), (next_links_stamp(), names));
        }
    }

    /// `id` is gone.
    fn remove(&mut self, id: &str) {
        self.changed_from(id, &[], &[]);
        self.entries.remove(id);
        self.written.remove(id);
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.written.clear();
        self.stamp = next_links_stamp();
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The ids that have an entry (what was read, not what it says).
    fn ids(&self) -> impl Iterator<Item = &String> {
        self.entries.keys()
    }

    fn keep(&mut self, mut keep: impl FnMut(&str) -> bool) {
        let gone = self
            .entries
            .keys()
            .chain(self.written.keys())
            .filter(|id| !keep(id));
        let gone: Vec<String> = gone.cloned().collect();
        for id in gone {
            self.remove(&id);
        }
    }

    /// The ids whose entry says `stale`: for dropping them, never for deciding anything else.
    fn matching(&self, stale: impl Fn(&str, &Parsed) -> bool) -> Vec<String> {
        self.entries
            .iter()
            .filter(|(id, (_, _, p))| stale(id, p))
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// All of it, or `only`'s entry (looked up, not scanned: the map is as long as the library).
    fn copy(&self, only: Option<&str>) -> Self {
        let copied = next_links_stamp();
        match only {
            None => Self {
                copied,
                ..self.clone()
            },
            Some(id) => {
                let entry = self.entries.get(id).map(|v| (id.to_string(), v.clone()));
                let written = self.written.get(id).map(|v| (id.to_string(), v.clone()));
                Self {
                    entries: entry.into_iter().collect(),
                    written: written.into_iter().collect(),
                    // it holds less than this one does
                    stamp: copied,
                    copied,
                }
            }
        }
    }

    /// Takes the entries of `from` this has none for, and what `from` wrote itself; the
    /// entries not kept are given back.
    fn adopt(&mut self, from: &mut Self) -> Vec<(web_time::SystemTime, u64, Parsed)> {
        let mut spare = vec![];
        for (id, (at, names)) in from.written.drain() {
            let newer_here = self.written.get(&id).is_some_and(|(mine, _)| *mine >= at);
            if at > from.copied && !newer_here {
                self.changed_from(&id, &names.0, &names.1);
                spare.extend(self.entries.remove(&id));
                self.written.insert(id, (at, names));
            }
        }
        for (id, c) in from.entries.drain() {
            // read before a write made here since the copy: older than what is known
            let written_since = self
                .written
                .get(&id)
                .is_some_and(|(at, _)| *at > from.copied);
            if written_since || self.entries.contains_key(&id) {
                spare.push(c);
                continue;
            }
            self.changed_from(&id, &c.2.files, &c.2.front);
            self.written.remove(&id);
            self.entries.insert(id, c);
        }
        spare
    }

    /// Every entry with its stamp, to be written to the cache file (which `get` checks when it is read back).
    fn stored(&self) -> impl Iterator<Item = (&String, &web_time::SystemTime, &u64, &Parsed)> {
        self.entries.iter().map(|(id, (m, l, p))| (id, m, l, p))
    }

    #[cfg(test)]
    fn entry_mut(&mut self, id: &str) -> Option<&mut Parsed> {
        self.entries.get_mut(id).map(|c| &mut c.2)
    }
}

/// `Store::parsed` kept between launches (#170): reading every document again
/// on launch took ~0.45 s a file on Windows, where each read is scanned. By
/// file path, so a cache never lends one file's text to another; the stamps
/// are this machine's mtimes, so it lives in the cache folder, not in the
/// (possibly synced) library. Bump `PARSED_CACHE` when what `list` takes from
/// a file changes; a release discards it anyway.
const PARSED_CACHE: u32 = 14;

#[derive(Serialize, Deserialize)]
struct ParsedCache {
    version: String,
    docs: HashMap<PathBuf, CachedDoc>,
}

#[derive(Serialize, Deserialize)]
struct CachedDoc {
    modified: web_time::SystemTime,
    len: u64,
    title: String,
    icon: Option<String>,
    body: String,
    reminders: Vec<(i64, i64, bool, bool)>,
    links: Vec<(String, usize, Vec<(String, Option<String>)>)>,
    #[serde(default)]
    files: Vec<String>,
    #[serde(default)]
    front: Vec<String>,
    #[serde(default)]
    delu_id: Option<String>,
    #[serde(default)]
    fingerprint: String,
}

/// `ParsedCache` as written: the same JSON, borrowed from `Store::parsed` (`Store::save_parsed`).
#[derive(Serialize)]
struct ParsedCacheRef<'a> {
    version: String,
    docs: DocsRef<'a>,
}

/// `ParsedCache::docs`, each entry serialized as it is reached.
struct DocsRef<'a>(&'a Store);

impl Serialize for DocsRef<'_> {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.collect_map(self.0.parsed.stored().map(|(id, modified, len, p)| {
            (
                self.0.path(id),
                CachedDocRef {
                    modified: *modified,
                    len: *len,
                    title: &p.title,
                    icon: p.icon.as_deref(),
                    body: &p.body,
                    reminders: p
                        .reminders
                        .iter()
                        .map(|r| (r.expire, r.notify, r.should_notify, r.whole_day))
                        .collect(),
                    links: p
                        .links
                        .iter()
                        .map(|l| (l.target.as_str(), l.block, l.line.as_slice()))
                        .collect(),
                    files: &p.files,
                    front: &p.front,
                    delu_id: p.delu_id.as_deref(),
                    fingerprint: &p.fingerprint,
                },
            )
        }))
    }
}

/// `CachedDoc`, borrowed.
#[derive(Serialize)]
struct CachedDocRef<'a> {
    modified: web_time::SystemTime,
    len: u64,
    title: &'a str,
    icon: Option<&'a str>,
    body: &'a str,
    reminders: Vec<(i64, i64, bool, bool)>,
    links: Vec<(&'a str, usize, &'a [(String, Option<String>)])>,
    files: &'a [String],
    front: &'a [String],
    delu_id: Option<&'a str>,
    fingerprint: &'a str,
}

/// A document's plain links to files, and its `[[…]]` links (`delu-wiki:`, which a move may
/// have to rewrite too, #522), each once.
fn file_links(doc: &Document) -> Vec<String> {
    let mut out: Vec<String> = doc
        .links()
        .into_iter()
        .filter(|l| layout::file_link(l))
        .collect();
    // `![[…]]` embeds name a page or file as `[[…]]` does: listed the same way.
    out.extend(
        crate::markdown::wiki_links(doc)
            .into_iter()
            .map(|raw| format!("delu-wiki:{raw}")),
    );
    out.sort();
    out.dedup();
    out
}

/// Whether `link`, written in the file `from` (an address, or `delu-wiki:…` as `[[…]]` is read),
/// leads to the page named `stem` whose file is `page`.
///
/// ```
/// use std::path::Path;
/// let (from, page) = (Path::new("/a/Work/Source.md"), Path::new("/a/Home/Plan.md"));
/// let leads = |link| delu_doc::store::link_leads_to(link, from, "Plan", page);
/// assert!(leads("delu-wiki:Plan|my words") && leads("../Home/Plan.md#Next"));
/// assert!(!leads("Plan.md") && !leads("delu-wiki:Other"));
/// ```
pub fn link_leads_to(link: &str, from: &Path, stem: &str, page: &Path) -> bool {
    match link.strip_prefix("delu-wiki:") {
        Some(raw) => crate::markdown::wiki_names_page(raw, stem),
        None => from
            .parent()
            .and_then(|dir| layout::link_target(dir, link))
            .is_some_and(|at| at == page),
    }
}

/// A path from a file's folder as a link is written (`layout::link_path` reads it back).
fn as_href(path: &str) -> String {
    path.replace('%', "%25")
        .replace('#', "%23")
        .replace('?', "%3F")
}

fn parsed_cache_version() -> String {
    format!("{}-{PARSED_CACHE}", env!("CARGO_PKG_VERSION"))
}

/// Beside the other things this computer keeps about `root` (named by `key`), in the cache folder.
fn parsed_cache_path(root: &Path, key: &str) -> PathBuf {
    #[cfg(any(test, feature = "test-state-root"))]
    let base = {
        let _ = root;
        crate::app_dirs::cache_dir()
    };
    #[cfg(not(any(test, feature = "test-state-root")))]
    let base = {
        let tmp = crate::vfs::temp_dir();
        if cfg!(test) || root.starts_with(&tmp) {
            tmp.join("delu-pad-local")
        } else {
            crate::app_dirs::cache_dir()
        }
    };
    base.join("list").join(format!("{key}.json"))
}

/// One write to the indexes: several copies of the app may share a library
/// (builds tested side by side), so this is a short mutex, not a
/// single-instance guard. Released when the write is done.
/// Empty: the lock a batch already holds.
struct WriteLock(Vec<crate::vfs::File>);

impl Drop for WriteLock {
    fn drop(&mut self) {
        for f in self.0.iter().rev() {
            let _ = f.unlock();
        }
    }
}

/// `path` opened (made if missing) and locked, waiting for whoever holds it.
fn lock_file(path: &Path) -> Result<crate::vfs::File> {
    if let Some(dir) = path.parent() {
        crate::vfs::create_dir_all(dir)?;
    }
    let f = crate::vfs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?;
    f.lock()?;
    Ok(f)
}

/// A held library write lock, from [`library_write_lock`]. Dropped (and the
/// files unlocked) at scope end, like the lock a store write takes.
#[allow(
    dead_code,
    reason = "RAII guard: the field is the lock itself, held by scope"
)]
pub struct LibraryWriteGuard(WriteLock);

/// Takes this computer's write lock on the library at `root`: the same lock
/// files (and order) a store write takes in `begin_write`, waiting for
/// whoever holds them. For outside writers that must not race an editor
/// save — Delu Sync's guarded applies (sync-protocol section 7.4 RC4) hold
/// this across their hash check and rename, so an open editor buffer can
/// never be overwritten mid-save.
///
/// # Errors
/// Propagates the underlying file/lock error; a failed lock never allows an
/// unguarded write.
pub fn library_write_lock(root: &Path) -> Result<LibraryWriteGuard> {
    Ok(LibraryWriteGuard(WriteLock(vec![
        lock_file(&lock_path_at(root))?,
        lock_file(&root.join(INTERNAL).join(".lock"))?,
    ])))
}

/// This computer's write lock on the library at `root` (sync.md 1.6): in
/// local data, as a lock in the top-level folder would only travel to other devices and
/// lock nothing there. Named by the library id in `format.json`, which goes
/// with the folder: the app (by folder key), the CLI and a lone
/// `open_at` (by `library_key`) all take the same one. Without an id yet
/// (before one is added, the old layout) it is `library_key`, and those
/// formats take `.delu/library/.lock` as well.
fn lock_path_at(root: &Path) -> PathBuf {
    let id = reread::<FormatMarker>(&root.join(INTERNAL).join("format.json"))
        .map(|m| m.id)
        .unwrap_or_default();
    let name = if !id.is_empty()
        && id.len() <= 64
        && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        id
    } else {
        library_key(root)
    };
    local_base(root).join("locks").join(format!("{name}.lock"))
}

/// A batch of writes (`Store::batch`): the lock is held throughout and the
/// index is written once at the end, not once per document.
#[derive(Default)]
struct Batch {
    lock: Option<WriteLock>,
    depth: u32,
    index: std::cell::Cell<bool>,
    dirs: std::cell::RefCell<Vec<PathBuf>>,
}

/// Version of the on-disk layout, kept in `.delu/library/format.json`. Bump it when
/// a change would make older builds misread the library. 4: real folders,
/// files named by title, internal data in `.delu/library/`. 5: what the files
/// cannot say split by device, `.delu/library/meta/<device id>.json` (`meta.rs`).
pub const FORMAT: u32 = 6;

/// Markdown pages this big are read and parsed off the main thread when opened (`Store::markdown_load`):
/// a 100 MB file took about 0.8 s to parse, which held the window.
pub const OFF_THREAD_BYTES: u64 = 1 << 20;

/// A big Markdown page to read and parse on another thread: `run` needs nothing of the `Store`.
pub struct MarkdownLoad {
    path: PathBuf,
    title: String,
    base: Option<PathBuf>,
}

/// What `MarkdownLoad::run` read: the text, as the baseline, and the parsed page.
pub struct ReadMarkdown {
    path: PathBuf,
    text: String,
    doc: Document,
}

impl MarkdownLoad {
    pub fn run(self) -> Result<ReadMarkdown> {
        let text = match crate::vfs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
                return Err(crate::not_utf8::NotUtf8.into());
            }
            Err(e) => return Err(e.into()),
        };
        let doc = crate::markdown::parse_file(&text, &self.title, self.base.as_deref());
        Ok(ReadMarkdown {
            path: self.path,
            text,
            doc,
        })
    }
}

/// `load` of a document still in iCloud.
pub const NOT_DOWNLOADED: &str =
    "This document is still downloading from iCloud. Open it again in a moment.";
/// The hidden folder holding the library's own data. It sits inside `.delu/`, beside the
/// vault sidecar (`.delu/format.json`, `.delu/graph`), and not in a folder of its own.
pub const INTERNAL: &str = ".delu/library";
/// The hidden folder holding pasted and inserted images and attachments.
pub const ASSETS: &str = ".assets";

#[path = "across.rs"]
mod across;
#[path = "comment_copies.rs"]
mod comment_copies;
pub use comment_copies::carried_log;
#[path = "folders.rs"]
mod folders;
#[path = "relink.rs"]
mod relink;
pub use relink::Relinks;
pub(crate) use relink::retarget_text;
#[path = "save_order.rs"]
mod save_order;
pub use save_order::Superseded;
#[path = "subdocs.rs"]
mod subdocs;
#[path = "welcome_import.rs"]
mod welcome_import;
pub use across::{
    MoveRecord, Moved, MovedExcept, Place, SettleJob, Wanted, carry_orphaned_logs,
    read_evidence_index, read_move_records, resolve_move_chain, scan_log_homes, settle_job_file,
};

/// A move refused because a folder it would have to change is locked (read-only).
#[derive(Debug)]
pub struct FolderLocked {
    name: String,
}

impl std::fmt::Display for FolderLocked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&crate::localized_format!(
            "文件夹 {} 无法更改。",
            "The folder {} can't be changed.",
            self.name
        ))
    }
}

/// `e`, the refusal of a rename of `from` to `to`, saying which folder is locked where a
/// permission was what failed: the one left, a moved folder itself, or the one gone to. One that
/// cannot be told stays unnamed. (On Windows a folder's read-only mark locks nothing.)
fn name_locked(e: anyhow::Error, from: &Path, to: &Path) -> anyhow::Error {
    let refused = e.chain().any(|c| {
        c.downcast_ref::<std::io::Error>()
            .is_some_and(|io| io.kind() == std::io::ErrorKind::PermissionDenied)
    });
    if !refused || cfg!(windows) {
        return e;
    }
    let locked = [from.parent(), Some(from), to.parent()]
        .into_iter()
        .flatten()
        .find(|d| crate::vfs::metadata(d).is_ok_and(|m| m.is_dir() && m.permissions().readonly()));
    match locked.and_then(Path::file_name) {
        Some(name) => {
            let name = name.to_string_lossy().into_owned();
            e.context(FolderLocked { name })
        }
        None => e,
    }
}

#[derive(Serialize, Deserialize)]
struct FormatMarker {
    format: u32,
    /// The library's own id, made with its `.delu/library/` and synced with it: what
    /// tells two top-level folders apart on every device (sync.md 3.6). Older builds
    /// ignore it; one written without it gets one on opening.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    id: String,
}

/// An entry of `.delu/library/index.json`, keyed by the path relative to the
/// library (folders end in `/`): what the files cannot say.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Attached {
    #[serde(default)]
    id: String,
    #[serde(default)]
    created: u64,
    #[serde(default)]
    modified: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pinned: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    starred: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pin_order: Option<String>,
    /// `Meta::pinned_at`, carried along; never on disk.
    #[serde(skip)]
    pinned_at: u64,
    #[serde(default, skip_serializing_if = "is_zero")]
    order: u64,
    #[serde(
        default,
        rename = "root_order",
        skip_serializing_if = "Option::is_none"
    )]
    top_order: Option<u64>,
    #[serde(default, skip_serializing_if = "PageWidth::is_standard")]
    width: PageWidth,
    #[serde(
        default = "catalogue_closed_default",
        skip_serializing_if = "Clone::clone"
    )]
    catalogue_closed: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    reading: bool,
    #[serde(default, skip_serializing_if = "InfoRow::is_default")]
    info: InfoRow,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    kept: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    table_widths: Vec<Vec<f32>>,
}

type DiskIndex = BTreeMap<String, Attached>;

impl Attached {
    fn of(id: &str, m: &Meta) -> Self {
        Attached {
            id: id.to_string(),
            created: m.created,
            modified: m.modified,
            pinned: m.pinned,
            starred: 0,
            pin_order: m.pin_order.clone(),
            pinned_at: m.pinned_at,
            order: m.order,
            top_order: m.top_order,
            width: m.width,
            catalogue_closed: m.catalogue_closed,
            reading: m.reading,
            info: m.info,
            kept: m.kept,
            table_widths: m.table_widths.clone(),
        }
    }
    /// `starred` is read (`take_star`), and `of` writes it no more: saving drops it from the disk.
    fn meta(&self) -> Meta {
        Meta {
            created: self.created,
            modified: self.modified,
            pinned: self.pinned || self.starred > 0,
            pin_order: self.pin_order.clone(),
            pinned_at: if self.pinned_at > 0 || self.pinned {
                self.pinned_at
            } else {
                self.starred
            },
            order: self.order,
            top_order: self.top_order,
            width: self.width,
            catalogue_closed: self.catalogue_closed,
            reading: self.reading,
            info: self.info,
            kept: self.kept,
            table_widths: self.table_widths.clone(),
            ..Default::default()
        }
    }
}

/// What belongs to this computer, not to the library (which may be synced):
/// kept per library in the local application data folder.
#[derive(Clone, Default, Serialize, Deserialize)]
struct Local {
    /// Document id → last opened.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    opened: BTreeMap<String, u64>,
    /// 本机文件: their paths are this computer's.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    files: BTreeMap<String, Meta>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    quick_note_size: Option<[f32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    window_size: Option<[f32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    window_origin: Option<[f32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    window_display: Option<String>,
}

/// The default library for someone new: `Delupad/notes` in the user's Documents
/// (`Store::default_in`, owner decision 13 Dec 2026; getting-started spec section 11.2).
pub const DEFAULT_PARENT_NAME: &str = "Delupad";
/// The notes folder inside the parent (`Store::notes_in`).
pub const DEFAULT_NAME: &str = "notes";
/// What the default was before that: a library by this name stays the default.
pub const PREV_DEFAULT_NAME: &str = "Delu Notes";
/// What builds before 2026-11-26 named it; a library by that name stays the default. The
/// name on disk does not change with the app's (Delupad since 2026-12-13): it is built
/// from parts so the old name stays out of the tree (guard brand).
pub const OLD_DEFAULT_NAME: &str = concat!("Delu ", "Pad");

/// `library.json`: where the library is when it isn't the default.
#[derive(Serialize, Deserialize)]
struct Location {
    path: PathBuf,
}

/// The library this run uses once first launch has picked it. Process-wide in the app;
/// per thread under `test-state-root`, where tests run beside each other and one test's
/// fresh root must not switch another's library mid-save (as the themes look already is).
#[cfg(not(any(test, feature = "test-state-root")))]
static ROOT: std::sync::RwLock<Option<PathBuf>> = std::sync::RwLock::new(None);
#[cfg(any(test, feature = "test-state-root"))]
thread_local! {
    static ROOT: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

fn root_get() -> Option<PathBuf> {
    #[cfg(any(test, feature = "test-state-root"))]
    {
        ROOT.with(|r| r.borrow().clone())
    }
    #[cfg(not(any(test, feature = "test-state-root")))]
    {
        ROOT.read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

fn root_set(root: PathBuf) {
    #[cfg(any(test, feature = "test-state-root"))]
    {
        ROOT.with(|r| *r.borrow_mut() = Some(root));
    }
    #[cfg(not(any(test, feature = "test-state-root")))]
    {
        *ROOT
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(root);
    }
}

/// The web build's library folder name, when it is not the default (a demo library names itself): see `set_web_title`.
static WEB_TITLE: std::sync::RwLock<Option<String>> = std::sync::RwLock::new(None);

/// Rename `tmp` over `path`. On Windows a file another program has just
/// opened (the virus scanner or the search indexer looking at what was
/// written a moment ago) refuses to be replaced for a few milliseconds:
/// `ERROR_ACCESS_DENIED` (5) or `ERROR_SHARING_VIOLATION` (32). Try again
/// for up to about a second before giving up.
fn replace(tmp: &Path, path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    for wait in [5, 10, 20, 40, 80, 160, 320, 400] {
        match crate::vfs::rename(tmp, path) {
            Err(e) if matches!(e.raw_os_error(), Some(5 | 32)) => {
                std::thread::sleep(std::time::Duration::from_millis(wait))
            }
            r => return r,
        }
    }
    crate::vfs::rename(tmp, path)
}

/// Whether `a` and `b` name one file on disk: the same path, or the same file number (a name in
/// another case on a case-insensitive disk). Where the system does not number its files (the web's
/// in-memory files, which tell case apart) only the same path is.
pub(crate) fn same_file_at(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    let (Ok(ma), Ok(mb)) = (a.fs_symlink_metadata(), b.fs_symlink_metadata()) else {
        return false;
    };
    match (crate::file_ids::of(a, &ma), crate::file_ids::of(b, &mb)) {
        (Some(x), Some(y)) => x.dev == y.dev && x.ino == y.ino,
        _ => false,
    }
}

/// Write `bytes` to `path` through a temporary file, so a crash leaves
/// either the old or the new contents.
pub(crate) fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> Result<()> {
    write_atomic_then(path, bytes, true)
}

/// How far a file is pushed to the disk before it replaces the old one.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Flush {
    /// Into the drive's own storage (F_FULLFSYNC on Apple systems): once written it survives a
    /// power cut. Documents, the 回收站, history, the FORMAT marker and migration plans.
    Full,
    /// Ordered before the rename that follows (F_BARRIERFSYNC on Apple systems): a power cut leaves
    /// the old file or the new one, never a torn one, without waiting for the drive's cache. The
    /// metadata shards (`meta::put_shard`); a write of many ends with one `Full` sync of their
    /// folder, which flushes the drive's cache for all of them. Elsewhere the same as `Full`.
    Ordered,
}

/// `file.sync_all()`, or with `Flush::Ordered` the barrier where the system has one.
#[cfg_attr(
    target_vendor = "apple",
    allow(
        unsafe_code,
        reason = "F_BARRIERFSYNC is only reachable through fcntl; the call carries a SAFETY note"
    )
)]
pub(crate) fn sync_file(file: &crate::vfs::File, flush: Flush) -> std::io::Result<()> {
    // Tests only (the `test-no-flush` feature, which no app build has): counted, not sent to the drive.
    #[cfg(feature = "test-no-flush")]
    if crate::flush::skip(flush == Flush::Ordered) {
        return Ok(());
    }
    #[cfg(target_vendor = "apple")]
    if flush == Flush::Ordered {
        use std::os::fd::AsRawFd;
        unsafe extern "C" {
            fn fcntl(fd: i32, cmd: i32, ...) -> i32;
        }
        const F_BARRIERFSYNC: i32 = 85;
        // SAFETY: the descriptor is `file`'s own and open; F_BARRIERFSYNC takes no argument.
        if unsafe { fcntl(file.as_raw_fd(), F_BARRIERFSYNC) } == 0 {
            return Ok(());
        }
        // A file system without barriers: the full sync below.
    }
    #[cfg(not(target_vendor = "apple"))]
    let _ = flush;
    file.sync_all()
}

/// `vfs::copy`, the copy pushed to the disk before what is written next: a picture a note names is
/// never left empty by a power cut that the note survives (C04-14). The barrier where the system has
/// one (`Flush::Ordered`), so a big paste does not wait for the drive's cache.
fn copy_synced(from: &Path, to: &Path) -> Result<()> {
    crate::vfs::copy(from, to)?;
    #[cfg(not(target_family = "wasm"))]
    // Opened for writing: Windows flushes only a handle that may write.
    sync_file(
        &crate::vfs::OpenOptions::new().write(true).open(to)?,
        Flush::Ordered,
    )?;
    Ok(())
}

/// `from`'s extended attributes and ACL laid on `to` (`copyfile`), best effort.
#[cfg(target_vendor = "apple")]
#[allow(
    unsafe_code,
    reason = "copyfile(3) has no std equivalent; the call carries a SAFETY note"
)]
fn copy_extended_attributes(from: &Path, to: &Path) {
    use std::os::unix::ffi::OsStrExt as _;
    unsafe extern "C" {
        fn copyfile(
            from: *const std::ffi::c_char,
            to: *const std::ffi::c_char,
            state: *mut std::ffi::c_void,
            flags: u32,
        ) -> i32;
    }
    const COPYFILE_ACL: u32 = 1 << 0;
    const COPYFILE_XATTR: u32 = 1 << 2;
    let (Ok(a), Ok(b)) = (
        std::ffi::CString::new(from.as_os_str().as_bytes()),
        std::ffi::CString::new(to.as_os_str().as_bytes()),
    ) else {
        return;
    };
    // SAFETY: two NUL-terminated paths that live across the call, no state, and flags that copy
    // only metadata (never the data or the mode).
    let _ = unsafe {
        copyfile(
            a.as_ptr(),
            b.as_ptr(),
            std::ptr::null_mut(),
            COPYFILE_ACL | COPYFILE_XATTR,
        )
    };
}

/// `write_atomic`; without `sync_dir` the folder's entry is left for the
/// caller to sync (a batch syncs each folder once, before its index).
fn write_atomic_then(path: &std::path::Path, bytes: &[u8], sync_dir: bool) -> Result<()> {
    write_atomic_with(path, bytes, sync_dir, Flush::Full, None)
}

/// `write_atomic_then` with the file synced as far as `flush` says before its rename.
/// `verify`, when given, runs on the target path after the temp file is synced
/// and immediately before the rename replaces it: the last moment an outside
/// change can still be refused (audit H2). The window that remains is that
/// check's own read plus the rename — milliseconds, against the whole
/// serialization it used to span.
pub(crate) fn write_atomic_with(
    path: &std::path::Path,
    bytes: &[u8],
    sync_dir: bool,
    flush: Flush,
    verify: Option<&dyn Fn(&std::path::Path) -> Result<()>>,
) -> Result<()> {
    if held(path) {
        return Err(not_written(path));
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".{}.tmp", uuid::Uuid::new_v4()));
    let tmp = PathBuf::from(tmp);
    #[cfg(test)]
    SYNCED_WRITES.with(|n| n.set(n.get() + 1));
    let result = (|| -> Result<()> {
        let mut file = crate::vfs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        // The file it replaces keeps what the user set on it: its mode (a note made private stays
        // private) and, on Apple systems, its extended attributes and ACL (Finder tags) (C04-06).
        #[cfg(unix)]
        if let Ok(was) = path.fs_metadata() {
            // Best effort: a disk without modes (exFAT, some shares) refuses it, and the save goes on.
            let _ = file.set_permissions(was.permissions());
            #[cfg(target_vendor = "apple")]
            copy_extended_attributes(path, &tmp);
        }
        file.write_all(bytes)?;
        sync_file(&file, flush)?;
        drop(file);
        #[cfg(test)]
        if meta::crash_point() {
            anyhow::bail!("simulated crash before replacing {}", path.display())
        }
        // Test hook (audit H2): runs after the temp file is synced, where an
        // outside change landing mid-save lands; `verify` below then sees it.
        #[cfg(test)]
        if let Some(hook) = BEFORE_RENAME.with(|h| h.borrow_mut().take()) {
            hook(path);
        }
        if let Some(verify) = verify {
            verify(path)?;
        }
        replace(&tmp, path).with_context(|| format!("replacing {}", path.display()))?;
        #[cfg(unix)]
        if sync_dir && let Some(parent) = path.parent() {
            sync_file(&crate::vfs::File::open(parent)?, flush)?;
        }
        // L9: on Windows a directory flushed through a handle makes the
        // rename itself durable; best-effort like every folder sync here
        // (where the folder will not open or flush, the rename is left as
        // far as it went). Elsewhere (wasm) there is no folder to sync.
        #[cfg(windows)]
        if sync_dir
            && let Some(parent) = path.parent()
            && let Ok(dir) = crate::vfs::File::open(parent)
        {
            let _ = sync_file(&dir, flush);
        }
        #[cfg(not(any(unix, windows)))]
        let _ = sync_dir;
        Ok(())
    })();
    if result.is_err() {
        let _ = crate::vfs::remove_file(&tmp);
    }
    result
}

/// An atomic write that refuses to land over a file that changed since
/// `expected` was read (audit H2): the target's bytes are compared again
/// after the temp file is synced, immediately before the rename. `None`
/// expects no file there. A difference is `ChangedOnDisk`, exactly as a
/// change that landed before the read is treated; the outside bytes stay.
pub(crate) fn write_atomic_checked(
    path: &std::path::Path,
    bytes: &[u8],
    expected: Option<&[u8]>,
) -> Result<()> {
    write_atomic_checked_then(path, bytes, expected, true)
}

/// `write_atomic_checked`; without `sync_dir` the folder's entry is left for the caller to sync,
/// as `write_atomic_then` leaves it.
pub(crate) fn write_atomic_checked_then(
    path: &std::path::Path,
    bytes: &[u8],
    expected: Option<&[u8]>,
    sync_dir: bool,
) -> Result<()> {
    let verify = |p: &std::path::Path| -> Result<()> {
        let now = match crate::vfs::read(p) {
            Ok(bytes) => Some(bytes),
            // Only a file that is not there is absent: one that cannot be read is not free.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
        let unchanged = match (expected, now.as_deref()) {
            (None, None) => true,
            (Some(want), Some(got)) => want == got,
            _ => false,
        };
        if unchanged {
            Ok(())
        } else {
            Err(ChangedOnDisk::new("the note changed on disk while it was saving").into())
        }
    };
    write_atomic_with(path, bytes, sync_dir, Flush::Full, Some(&verify))
}

/// A page's text with the ways a file name is written undone: Markdown
/// percent-encodes (`%20` for a space) and may backslash-escape punctuation
/// (`a\_b.png`), DocxXML escapes (`&amp;` for `&`), and none of it is the name
/// on disk. Deliberately loose — a name that only appears in prose keeps its
/// file, which costs nothing and loses nothing. Lossy where
/// `markdown::percent_decode` gives up: one `%C4%E3` that is not UTF-8 (a
/// GBK link) must not leave the rest of the page undecoded.
fn decoded(text: &str) -> String {
    let unescaped = text
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    let b = unescaped.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |at: usize| {
            b.get(at)
                .and_then(|&c| (c as char).to_digit(16))
                .map(|d| d as u8)
        };
        match (b[i], hex(i + 1), hex(i + 2), b.get(i + 1)) {
            (b'%', Some(h), Some(l), _) => {
                out.push(h << 4 | l);
                i += 3
            }
            (b'\\', _, _, Some(&c)) if c.is_ascii_punctuation() => {
                out.push(c);
                i += 2
            }
            (c, ..) => {
                out.push(c);
                i += 1
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Replace a cache file through a temporary file, without syncing it to
/// the disk (a sync costs up to a good part of a second on a busy disk): a
/// crash can leave an old, empty or torn copy, which its reader discards.
fn not_written(path: &Path) -> anyhow::Error {
    anyhow::anyhow!(
        "{} is still only in iCloud and wasn't written, so as not to overwrite another device's data",
        path.file_name()
            .map(|n| n.to_string_lossy())
            .unwrap_or_default()
    )
}

fn write_cache(path: &std::path::Path, bytes: &[u8]) -> Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".{}.tmp", uuid::Uuid::new_v4()));
    let tmp = PathBuf::from(tmp);
    // The parsed cache holds note text: owner-only, like the other app-internal files.
    let r = crate::vfs::write_private(&tmp, bytes).and_then(|_| replace(&tmp, path));
    if r.is_err() {
        let _ = crate::vfs::remove_file(&tmp);
    }
    Ok(r?)
}

fn with_suffix(path: &std::path::Path, suffix: &str) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(suffix);
    PathBuf::from(p)
}

/// The library's own files passed over this run because they were still only
/// in iCloud (#406): read as missing, and never written, so this device's
/// empty stand-in can't replace what another device wrote.
static HELD: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

/// Whether `path` is a cloud-only placeholder; if so it is held (see `HELD`).
pub(crate) fn hold_dataless(path: &Path) -> bool {
    if !crate::vfs::is_dataless(path) {
        return false;
    }
    let mut h = HELD
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if !h.iter().any(|p| p == path) {
        h.push(path.to_path_buf());
    }
    true
}

fn held(path: &Path) -> bool {
    HELD.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .any(|p| p == path)
}

/// The warning for a file of the library's own passed over by `hold_dataless`.
pub(crate) fn not_downloaded(what: &str) -> String {
    format!("{what} is still only in iCloud and wasn't read this time")
}

/// Read a JSON index written by `save_json`. A file that exists but does not
/// parse is set aside as `<name>.corrupt-<time>` (never overwritten) and the
/// previous version, `<name>.bak`, is used instead. One still only in iCloud
/// is neither: read as missing and held, with a warning.
fn load_json<T: serde::de::DeserializeOwned + Default>(
    path: &std::path::Path,
    what: &str,
    warnings: &mut Vec<String>,
) -> T {
    if hold_dataless(path) {
        warnings.push(not_downloaded(what));
        return T::default();
    }
    let bytes = match crate::vfs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return T::default(),
        Err(e) => {
            warnings.push(format!("Could not read {what}: {e}"));
            return T::default();
        }
    };
    if let Ok(v) = serde_json::from_slice(&bytes) {
        return v;
    }
    let aside = with_suffix(path, &format!(".corrupt-{}", now()));
    let _ = crate::vfs::rename(path, &aside);
    let name = aside
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    match crate::vfs::read(with_suffix(path, ".bak"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
    {
        Some(v) => {
            warnings.push(format!(
                "{what} was damaged and restored from backup (original retained as {name})."
            ));
            v
        }
        None => {
            warnings.push(format!("{what} was damaged with no usable backup. Some pins, order and other information were reset (original retained as {name})."));
            T::default()
        }
    }
}

/// A JSON file as another copy of the app left it, if it can be read right now.
/// The entries of `.delu/library/index.json` for files of kinds this build does not know.
fn foreign_of(disk: &DiskIndex) -> DiskIndex {
    disk.iter()
        .filter(|(k, _)| {
            !k.ends_with('/') && !k.split('/').any(unlisted_part) && DocKind::of_name(k).is_none()
        })
        .map(|(k, a)| (k.clone(), a.clone()))
        .collect()
}

fn reread<T: serde::de::DeserializeOwned>(path: &std::path::Path) -> Option<T> {
    if hold_dataless(path) {
        return None;
    }
    serde_json::from_slice(&crate::vfs::read(path).ok()?).ok()
}

/// Atomically replace a JSON index, keeping the version it replaces as
/// `<name>.bak` for `load_json`. Unchanged contents are not rewritten (a
/// synced library would upload every rewrite).
fn save_json<T: Serialize>(path: &std::path::Path, v: &T) -> Result<()> {
    if hold_dataless(path) {
        return Err(not_written(path));
    }
    let bytes = serde_json::to_vec_pretty(v)?;
    match crate::vfs::read(path) {
        Ok(old) if old == bytes => return Ok(()),
        Ok(old) => write_atomic(&with_suffix(path, ".bak"), &old)?,
        Err(_) => {}
    }
    write_atomic(path, &bytes)
}

/// Image path for an image block source in the library at `root` (only local files are
/// displayed).
pub fn image_path_in(root: &Path, src: &str) -> Option<PathBuf> {
    // `file://` decoded, without the `?lastModify=…` Obsidian adds (`markdown::file_url`).
    let p = crate::markdown::file_url(src).unwrap_or_else(|| PathBuf::from(src));
    // A path on another computer (`\\host\share`, `file:////host/…`) is never looked at: on
    // Windows that alone opens a connection to the host, with no click (X05-07). Only the same
    // name in this library's images folder can stand for it.
    if network_path(src) || network_path(&p.to_string_lossy()) {
        return in_assets(root, &p.to_string_lossy());
    }
    if p.fs_is_absolute() {
        return Some(moved_asset(root, &p).unwrap_or(p));
    }
    // Another system's absolute path: the same file in this library's images folder.
    if crate::paths::is_absolute_anywhere(src) {
        return in_assets(root, src);
    }
    // Relative to the library (`.assets/…`, either separator); not a URI or a cloud token.
    (!src.is_empty() && !src.contains(':') && src.contains(['/', '\\']))
        .then(|| crate::paths::resolve(src, root))
}

/// Whether `s` names a file on another computer: a UNC path (`\\host\share`, `//host/share`,
/// `\\?\UNC\host`), not a local path written the long way (`\\?\C:\…`).
pub fn network_path(s: &str) -> bool {
    let s = s.replace('\\', "/");
    let Some(rest) = s.strip_prefix("//") else {
        return false;
    };
    match rest.strip_prefix("?/").or_else(|| rest.strip_prefix("./")) {
        Some(verbatim) => verbatim
            .get(..4)
            .is_some_and(|u| u.eq_ignore_ascii_case("unc/")),
        None => true,
    }
}

/// Pages from before docs/architecture/FORMAT.md's path rule keep images and attachments by
/// absolute path (pasted ones too), so one that is gone may just have moved with the library: `assets/` became
/// `.assets/` in the move to real folders (#213), or the library itself was
/// moved. The same file in this library's images folder, when it is there.
fn moved_asset(root: &Path, p: &Path) -> Option<PathBuf> {
    if p.fs_exists() {
        return None;
    }
    in_assets(root, &p.to_string_lossy())
}

/// The file an absolute path `written` names (this system's or another's: either
/// separator) as it is in the library at `root`'s images folder, when it is there:
/// the part after its last `assets` / `.assets` folder.
fn in_assets(root: &Path, written: &str) -> Option<PathBuf> {
    let parts: Vec<&str> = crate::paths::parts(written).collect();
    let dir = Store::assets_in(root);
    // The last folder so named that leads to a file; a file may be named `assets` itself.
    (0..parts.len())
        .rev()
        .filter(|&i| matches!(parts[i], "assets" | ".assets"))
        .find_map(|i| {
            let rest = &parts[i + 1..];
            if rest.is_empty() || rest.contains(&"..") {
                return None;
            }
            Some(rest.iter().fold(dir.clone(), |p, s| p.join(s))).filter(|q| q.fs_exists())
        })
}

/// Export only files belonging to this library, including after symlink resolution.
pub fn export_path_in(root: &std::path::Path, src: &str) -> Option<PathBuf> {
    let root = root.fs_canonicalize().ok()?;
    let url = crate::markdown::file_url(src);
    let raw = url.as_deref().unwrap_or(std::path::Path::new(src));
    let path = if raw.fs_is_absolute() {
        moved_asset(&root, raw).unwrap_or_else(|| raw.to_path_buf())
    } else {
        root.join(raw)
    }
    .fs_canonicalize()
    .ok()?;
    (path.starts_with(root) && path.fs_is_file()).then_some(path)
}

pub const EXPORT_FILE_LIMIT: u64 = 256 * 1024 * 1024;

/// Bound the actual read as well as metadata: files can grow after inspection.
pub fn read_bounded(path: &std::path::Path, limit: u64) -> Result<Vec<u8>> {
    use std::io::Read;
    let file = crate::vfs::File::open(path)?;
    anyhow::ensure!(
        file.metadata()?.len() <= limit,
        "File exceeds the export size limit"
    );
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    anyhow::ensure!(
        bytes.len() as u64 <= limit,
        "File exceeds the export size limit"
    );
    Ok(bytes)
}

/// A short stable name for a library folder, for data kept about it elsewhere:
/// a lone `Store`'s (tests, `DELU_HOME`). A top-level folder's is its key in
/// `folders.json` instead, which a rename leaves alone (`Store::open_at_as`).
///
/// A SHA-1 of the path's parts, so the name is the same from build to build (C04-04): `std`'s
/// `DefaultHasher`, which named it before, may change with the toolchain.
pub fn library_key(root: &Path) -> String {
    let mut hash = sha1_smol::Sha1::new();
    for part in root.components() {
        hash.update(part.as_os_str().as_encoded_bytes());
        hash.update(b"\0");
    }
    let mut key = hash.digest().to_string();
    key.truncate(16);
    key
}

/// The name `library_key` gave before it was stable (`DefaultHasher`, as this toolchain has it):
/// what was kept under it is taken over once (`Store::adopt_path_data`).
fn legacy_library_key(root: &Path) -> String {
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    root.hash(&mut hash);
    format!("{:016x}", hash.finish())
}

/// Where this computer keeps what is not `root`'s own: the application data
/// folder, by library (`key`); a temporary one for tests and libraries in the
/// temporary folder (scripted runs), which never touch the real one.
fn local_file_for(root: &Path, key: &str) -> PathBuf {
    local_base(root)
        .join("libraries")
        .join(format!("{key}.json"))
}

/// The application data folder `local_file_for` uses; `root` empty: this
/// computer's (a scripted run with `DELU_HOME` gets a temporary one).
fn local_base(root: &Path) -> PathBuf {
    #[cfg(any(test, feature = "test-state-root"))]
    {
        let _ = root;
        crate::app_dirs::data_dir().join("local")
    }
    #[cfg(not(any(test, feature = "test-state-root")))]
    {
        let tmp = crate::vfs::temp_dir();
        let scripted = root.as_os_str().is_empty() && std::env::var_os("DELU_HOME").is_some();
        if cfg!(test)
            || scripted
            || (!root.as_os_str().is_empty()
                && (root.starts_with(&tmp)
                    || tmp.fs_canonicalize().is_ok_and(|t| root.starts_with(t))))
        {
            tmp.join("delu-pad-local")
        } else {
            crate::app_dirs::data_dir()
        }
    }
}

const BAD_ID: &str = "Invalid note ID";
const FROM_OUTSIDE: &str =
    "The restored note was a file outside the library; it was put in the library";
/// A 回收站 entry, or where it would go back to, that leads out of the library.
const OUTSIDE: &str = "This Trash item points outside the library and was not restored";

/// The note id of the Markdown file at `page`, read from the file.
fn note_id_in(page: &Path) -> Option<String> {
    let name = page.file_name()?.to_str()?;
    if !matches!(DocKind::of_name(name), Some((_, true))) {
        return None;
    }
    delu_md::identity_note_id(&crate::vfs::read_to_string(page).ok()?)
}

/// Whether `id` (read from an index or a 回收站 record another copy wrote) can name a
/// file: a UUID, or one plain file name (no separator, no `.`, no device name).
fn safe_entry_id(id: &str) -> bool {
    (id.len() == 36 && uuid::Uuid::try_parse(id).is_ok())
        || (!id.is_empty() && !id.contains('.') && layout::file_name_for(id) == id)
}

/// The note id of 回收站 key `key`: the key itself, but for one `Store::set_aside` made.
fn own_id(key: &str) -> &str {
    match key.rsplit_once('~') {
        Some((id, n))
            if !n.is_empty()
                && n.bytes().all(|b| b.is_ascii_digit())
                && uuid::Uuid::try_parse(id).is_ok() =>
        {
            id
        }
        _ => key,
    }
}

/// The 回收站 records whose ids are `safe_entry_id`.
fn checked_trash(mut entries: HashMap<String, Trashed>) -> HashMap<String, Trashed> {
    entries.retain(|id, _| safe_entry_id(id));
    entries
}

/// Whether an index key (a relative path, folders ending in `/`) is one
/// this build lists: not hidden, and of a kind it knows.
fn listed(key: &str) -> bool {
    let rel = key.trim_end_matches('/');
    !(rel.is_empty()
        || rel.split('/').any(unlisted_part)
        || (!key.ends_with('/') && DocKind::of_name(rel).is_none()))
}

/// A path segment of an index key that is never listed: empty, hidden (`.`, `..`), or
/// on Windows one with `\` or `:` (another separator, a drive or a stream there). On
/// macOS those are names like any other: a Finder name with `/` is `:` on disk.
fn unlisted_part(p: &str) -> bool {
    p.is_empty() || p.starts_with('.') || (cfg!(windows) && p.contains(['\\', ':']))
}

/// The recovery copies (`Store::recover_later`) of library `key`.
fn recovery_dir_for(key: &str) -> PathBuf {
    crate::app_dirs::data_dir().join("recovery").join(key)
}

/// The id, name and parent of every library entry, from where it is.
fn derive_tree(index: &mut HashMap<String, Meta>) {
    let folders: HashMap<String, String> = index
        .iter()
        .filter(|(_, m)| m.folder.is_some() && !m.rel.is_empty())
        .map(|(k, m)| (m.rel.clone(), k.clone()))
        .collect();
    for m in index.values_mut() {
        if m.local() || m.rel.is_empty() {
            continue;
        }
        let name = base_name(&m.rel).to_string();
        if m.folder.is_some() {
            m.folder = Some(name);
        } else {
            (m.kind, m.markdown) = DocKind::of_name(&name).unwrap_or_default();
            m.name = m.named_by_file().then(|| stem_of(&name).to_string());
        }
        let up = parent_rel(&m.rel);
        m.parent = (!up.is_empty()).then(|| folders.get(up).cloned()).flatten();
    }
}

/// A doc file's extension in the library: the one it has (`.markdown`, `.MD` …), else its kind's.
fn ext_of(m: &Meta) -> &str {
    let name = base_name(&m.rel);
    match name.rsplit_once('.') {
        Some((_, e)) if DocKind::of_name(name) == Some((m.kind, m.markdown)) => e,
        _ => m.kind.ext(m.markdown),
    }
}

/// `replace_text` refused: the file on disk is not the text the caller
/// picked against (`expect_current`). Nothing was written and no snapshot
/// was taken; the caller clears its picks and starts again against the new
/// text (history-scrub spec section 1.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChangedOnDisk(&'static str);

impl ChangedOnDisk {
    pub(crate) fn new(message: &'static str) -> Self {
        Self(message)
    }
}

impl std::fmt::Display for ChangedOnDisk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for ChangedOnDisk {}

/// An editor's save refused: this library holds no text that an editor opened for the id, so the save
/// has nothing to be compared with. Another top-level folder's note of the same name has the same id;
/// writing could replace a file nobody showed. Nothing was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotOpened;

impl std::fmt::Display for NotOpened {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("this may not be the file you opened, so nothing was written")
    }
}

impl std::error::Error for NotOpened {}

impl Store {
    /// The top-level folder being worked in (each top-level folder is a library of its
    /// own): the one holding the document in front, which pasted images go to
    /// and its 画板 files resolve against. Before any is chosen,
    /// the library builds before top-level folders used (`legacy_dir`).
    pub fn active_dir() -> PathBuf {
        if let Some(p) = root_get() {
            return p;
        }
        Self::legacy_dir()
    }

    /// The web build's library takes this name in the sidebar (its folder's own name) instead of "Field Notes".
    /// Set once, before the first `active_dir`.
    pub fn set_web_title(title: &str) {
        if let Ok(mut t) = WEB_TITLE.write() {
            *t = Some(file_name_for(title.trim()));
        }
    }

    /// Make `root` the one `active_dir` names: the top-level folder of the document in front.
    pub fn set_active_dir(root: &Path) {
        root_set(root.to_path_buf());
    }

    /// The one library of builds before top-level folders: `DELU_HOME`, else the
    /// folder picked at first launch (`library.json`), else a folder of its
    /// own in the user's Documents, where they can see and back it up.
    pub fn legacy_dir() -> PathBuf {
        #[cfg(any(test, feature = "test-state-root"))]
        {
            Self::chosen(
                crate::vfs::read(Self::location_file())
                    .ok()
                    .and_then(|b| serde_json::from_slice::<Location>(&b).ok())
                    .map(|l| l.path),
                Self::default_dir,
            )
        }
        #[cfg(not(any(test, feature = "test-state-root")))]
        std::env::var_os("DELU_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                Self::chosen(
                    crate::vfs::read(Self::location_file())
                        .ok()
                        .and_then(|b| serde_json::from_slice::<Location>(&b).ok())
                        .map(|l| l.path),
                    Self::default_dir,
                )
            })
    }

    /// Whether `root` is where every build, earlier ones too, finds the library without
    /// `library.json`: `Delupad` in `docs`.
    fn needs_no_pointer(root: &Path, docs: &Path) -> bool {
        root == docs.join(OLD_DEFAULT_NAME)
    }

    /// The library `library.json` names (`remembered`) when it names one, else the default.
    fn chosen(remembered: Option<PathBuf>, default: impl FnOnce() -> PathBuf) -> PathBuf {
        remembered
            .filter(|p| p.fs_is_absolute())
            .unwrap_or_else(default)
    }

    pub fn default_dir() -> PathBuf {
        // The web build's library lives in memory (vfs).
        if cfg!(target_family = "wasm") {
            let title = WEB_TITLE.read().ok().and_then(|t| t.clone());
            return PathBuf::from("/").join(title.as_deref().unwrap_or("Field Notes"));
        }
        Self::default_in(&Self::documents())
    }

    /// The user's Documents, where the default library lives.
    fn documents() -> PathBuf {
        #[cfg(any(test, feature = "test-state-root"))]
        {
            let dir = crate::app_dirs::data_dir().join("Documents");
            crate::app_dirs::check(&dir);
            dir
        }
        #[cfg(not(any(test, feature = "test-state-root")))]
        dirs::document_dir()
            .or_else(|| dirs::home_dir().map(|h| h.join("Documents")))
            .unwrap_or_else(|| PathBuf::from("."))
    }

    /// The default library in `docs` (the user's Documents): `Delupad/notes` for someone
    /// new. A library under an earlier default name (`PREV_DEFAULT_NAME`, then
    /// `OLD_DEFAULT_NAME`) stays the default wherever it is there, even beside it:
    /// nobody's library is renamed, moved or doubled. A folder at any of those paths that
    /// is not ours (no `.delu/`) is never silently adopted or written into: the next free
    /// name ("notes 2", …) inside the parent is.
    pub fn default_in(docs: &Path) -> PathBuf {
        let old = docs.join(OLD_DEFAULT_NAME);
        if old.fs_is_dir() && Self::is_library(&old) {
            return old;
        }
        let prev = docs.join(PREV_DEFAULT_NAME);
        if prev.fs_is_dir() && Self::is_library(&prev) {
            return prev;
        }
        // The parent itself taken by a file: the next free parent name holds the notes.
        let mut parent = docs.join(DEFAULT_PARENT_NAME);
        let mut n = 2;
        while parent.fs_exists() && !parent.fs_is_dir() {
            parent = docs.join(format!("{DEFAULT_PARENT_NAME} {n}"));
            n += 1;
        }
        Self::notes_in(&parent)
    }

    /// The notes folder to create in `parent`: `notes` when it is free or already ours
    /// (has `.delu/`), else the next free name a stranger's folder has not taken.
    pub fn notes_in(parent: &Path) -> PathBuf {
        let mut candidate = parent.join(DEFAULT_NAME);
        let mut n = 2;
        while candidate.fs_exists() && !Self::is_library(&candidate) {
            candidate = parent.join(format!("{DEFAULT_NAME} {n}"));
            n += 1;
        }
        candidate
    }

    /// The first launch's Demo library: `Demo` in the user's Documents, a library of its own
    /// beside the default one, so a demo full of notes is never mixed into the notes the
    /// person writes (`src/welcome.rs` seeds it from the bundled demo bundle).
    #[cfg(not(target_family = "wasm"))]
    pub fn demo_dir() -> PathBuf {
        Self::documents().join("Demo")
    }

    /// 应用级设置: preferences, shortcuts, themes, emoji and the window's
    /// state, this computer's and apart from every top-level folder (each top-level folder keeps its
    /// own in its `.delu/library/`). Test runs (`DELU_HOME`) and the web build keep
    /// them beside their library, as before. The first run after top-level folders copies
    /// them from the library that held them; that copy stays for older builds.
    pub fn settings_dir() -> PathBuf {
        let legacy = || {
            let root = Self::legacy_dir();
            if Self::flat_at(&root) {
                root
            } else {
                root.join(INTERNAL)
            }
        };
        if !cfg!(any(test, feature = "test-state-root"))
            && (std::env::var_os("DELU_HOME").is_some() || cfg!(target_family = "wasm"))
        {
            let d = legacy();
            let _ = crate::vfs::create_dir_all(&d);
            return d;
        }
        let done = crate::app_dirs::data_dir().join("settings");
        if !done.fs_is_dir() {
            // Made beside it and renamed into place whole: a quit midway leaves no half-copied
            // folder that would stop the copy from ever being made again (C04-15).
            let d = done.with_file_name(format!("settings.{}.partial", uuid::Uuid::new_v4()));
            let from = legacy();
            let _ = crate::vfs::create_dir_all(&d);
            for name in [
                "preferences.json",
                "shortcuts.json",
                "emoji.json",
                "settings.json",
            ] {
                if from.join(name).fs_is_file() {
                    let _ = crate::vfs::copy(from.join(name), d.join(name));
                }
            }
            if let Ok(rd) = crate::vfs::read_dir(from.join("themes")) {
                let _ = crate::vfs::create_dir_all(d.join("themes"));
                for e in rd.flatten() {
                    if e.path().fs_is_file() {
                        let _ = crate::vfs::copy(e.path(), d.join("themes").join(e.file_name()));
                    }
                }
            }
            // The window's place was this computer's state about that library.
            let legacy = Self::legacy_dir();
            let local: Local = reread(&local_file_for(&legacy, &library_key(&legacy)))
                .or_else(|| reread(&local_file_for(&legacy, &legacy_library_key(&legacy))))
                .unwrap_or_default();
            let mut s: Settings = reread(&d.join("settings.json")).unwrap_or_default();
            (
                s.window_size,
                s.window_origin,
                s.window_display,
                s.quick_note_size,
            ) = (
                local.window_size,
                local.window_origin,
                local.window_display,
                local.quick_note_size.or(s.quick_note_size),
            );
            if let Ok(b) = serde_json::to_vec_pretty(&s) {
                let _ = write_atomic(&d.join("settings.json"), &b);
            }
            // Another process may have put its copy there first: that one is kept.
            if crate::vfs::rename(&d, &done).is_err() {
                let _ = crate::vfs::remove_dir_all(&d);
            }
            let _ = crate::vfs::create_dir_all(&done);
        }
        done
    }

    /// Top-level folder `root`'s look: its `look` in `.delu/library/settings.json`, else what its
    /// `.delu/library/preferences.json` (where builds before top-level folders kept it) says.
    /// FORMAT 5: the `look.` fields of `_root` in the devices' files.
    pub fn look_at(root: &Path) -> FolderLook {
        let internal = if Self::flat_at(root) {
            root.to_path_buf()
        } else {
            root.join(INTERNAL)
        };
        if Self::format_at(root) >= 5 {
            let o = meta::load(root, &device().id, &mut vec![]).root_object("look.");
            if o.as_object().is_some_and(|o| !o.is_empty()) {
                return serde_json::from_value(o).unwrap_or_default();
            }
        }
        #[derive(Deserialize, Default)]
        struct Holder {
            #[serde(default)]
            look: Option<FolderLook>,
        }
        if let Some(l) = reread::<Holder>(&internal.join("settings.json")).and_then(|h| h.look) {
            return l;
        }
        #[derive(Deserialize, Default)]
        struct Old {
            #[serde(default)]
            theme: Option<String>,
            #[serde(default)]
            feishu: Option<bool>,
            #[serde(default)]
            doc_family: Option<String>,
        }
        let o: Old = reread(&internal.join("preferences.json")).unwrap_or_default();
        FolderLook {
            theme: o.theme,
            feishu: o.feishu,
            doc_family: o.doc_family,
            doc_size: None,
        }
    }

    pub fn save_look_at(root: &Path, look: &FolderLook) -> Result<()> {
        let internal = if Self::flat_at(root) {
            root.to_path_buf()
        } else {
            root.join(INTERNAL)
        };
        if Self::format_at(root) >= 5 {
            // Each field on its own: a theme picked here and a font picked there both stay.
            // Compared with what the devices' files hold, not with `look_at`'s fallbacks: the
            // first save writes every field. (Against the old preferences.json, which under
            // DELU_HOME is the one just saved, a new font looked unchanged and was left
            // out; the look then had fields, so the next launch read only those.)
            let was = meta::load(root, &device().id, &mut vec![]).root_object("look.");
            let now = serde_json::to_value(look)?;
            let mut keys: BTreeMap<String, ()> = BTreeMap::new();
            for v in [&was, &now] {
                if let Some(o) = v.as_object() {
                    keys.extend(o.keys().map(|k| (k.clone(), ())));
                }
            }
            let changes: Vec<_> = keys
                .into_keys()
                .filter(|k| was.get(k) != now.get(k))
                .map(|k| {
                    (
                        meta::FOLDER_ITEM.to_string(),
                        format!("look.{k}"),
                        now.get(&k).cloned().unwrap_or(serde_json::Value::Null),
                    )
                })
                .collect();
            if changes.is_empty() {
                return Ok(());
            }
            return meta::commit(
                root,
                &device(),
                &std::cell::Cell::new(0),
                changes,
                &mut vec![],
            )
            .map(|_| ());
        }
        let path = internal.join("settings.json");
        let mut v: serde_json::Value = reread(&path).unwrap_or_else(|| serde_json::json!({}));
        if !v.is_object() {
            v = serde_json::json!({});
        }
        v["look"] = serde_json::to_value(look)?;
        crate::vfs::create_dir_all(&internal)?;
        save_json(&path, &v)
    }

    /// Top-level folder `root`'s themes folder.
    pub fn themes_dir_of(root: &Path) -> PathBuf {
        if Self::flat_at(root) {
            root.join("themes")
        } else {
            root.join(INTERNAL).join("themes")
        }
    }

    /// The 应用级 part of `Settings` (sidebar width, folder page view, windows),
    /// from `settings_dir`.
    pub fn app_settings() -> Settings {
        reread(&Self::settings_dir().join("settings.json")).unwrap_or_default()
    }

    pub fn save_app_settings(s: &Settings) -> Result<()> {
        save_json(&Self::settings_dir().join("settings.json"), s)
    }

    /// Whether `root` is (still) in the old layout.
    pub fn flat_at(root: &Path) -> bool {
        !root.join(INTERNAL).join("format.json").fs_is_file() && migrate::legacy(root)
    }

    /// Where images and attachments are in library `root`.
    pub fn assets_in(root: &Path) -> PathBuf {
        root.join(if Self::flat_at(root) {
            "assets"
        } else {
            ASSETS
        })
    }

    /// What the library's files are, without reading them: changes when a
    /// document or folder is added, removed or renamed (by hand, or a model
    /// writing a note), not when one is saved. Cheap enough to poll.
    pub fn shape_at(root: &Path) -> u64 {
        shape::read(&shape::directory(root), &mut |_| {}).0
    }

    /// 设置 › 文档库 › 未使用资源 (#237): the files at the top of the asset
    /// folder that nothing mentions. Everything that can hold a reference is
    /// read: the documents (either layout, 画板 included) and their `.bak`
    /// copies; the 回收站 and the version history — restoring a page or an old
    /// version must not bring back a missing picture; `outside`, the 本机文件 and 本机文件夹, since a picture pasted into them
    /// is copied here too; and `live`, the references open editors hold that
    /// the disk does not: unsaved text, and the undo and redo snapshots.
    /// A name is matched as a name, with the ways it is written down undone
    /// first (Markdown percent-encodes a space, DocxXML escapes `&`). Whatever
    /// cannot be read — a file, a folder, an iCloud placeholder not downloaded
    /// yet, an outside folder on a disk not attached — makes the sweep fail:
    /// nothing is offered rather than something in use taken away.
    /// Standalone so it can run off the UI thread.
    ///
    /// `others` are the other open libraries. Released versions could save a note's picture in one
    /// of them, so a path through this folder (absolute or `../`) on their pages is a use too.
    pub fn unused_assets_at(
        root: PathBuf,
        live: Vec<String>,
        outside: Vec<PathBuf>,
        others: Vec<PathBuf>,
    ) -> Result<Vec<(String, u64)>> {
        /// Every file under `dir`: a trashed folder keeps its pages inside it.
        fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
            let rd = match crate::vfs::read_dir(dir) {
                Ok(rd) => rd,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                Err(e) => return Err(e).with_context(|| format!("reading {}", dir.display())),
            };
            for e in rd {
                let e = e?;
                let t = e.file_type()?;
                if t.fs_is_dir() {
                    walk(&e.path(), out)?
                } else if t.fs_is_file() {
                    out.push(e.path())
                }
            }
            Ok(())
        }
        /// The pages under `dir`; a scan that could not see them all is refused. The folders it went through go to `dirs`.
        fn scan(dir: &Path, out: &mut Vec<PathBuf>, dirs: &mut Vec<PathBuf>) -> Result<()> {
            // Every file that may be a page is read, ours or not: nothing in use is offered.
            let found = layout::scan(dir, &mut |_, _, _, _| true);
            if found.partial {
                anyhow::bail!("a folder under {} could not be read", dir.display())
            }
            if let Some(p) = found.pending.first() {
                anyhow::bail!("{} is not downloaded from iCloud", dir.join(p).display())
            }
            out.extend(found.docs.iter().map(|rel| dir.join(rel)));
            dirs.extend(
                found
                    .dirs
                    .iter()
                    .chain(&found.empty)
                    .map(|rel| dir.join(rel)),
            );
            Ok(())
        }
        /// Everything of one library that can hold a reference: its pages and their `.bak`
        /// copies, its 回收站 and history. The folders the pages are in go to `dirs`.
        fn library_pages(
            root: &Path,
            out: &mut Vec<PathBuf>,
            dirs: &mut Vec<PathBuf>,
        ) -> Result<()> {
            let flat = Store::flat_at(root);
            let internal = if flat {
                root.to_path_buf()
            } else {
                root.join(INTERNAL)
            };
            let mut docs = vec![];
            scan(
                &if flat {
                    root.join("docs")
                } else {
                    root.to_path_buf()
                },
                &mut docs,
                dirs,
            )?;
            out.extend(docs.iter().map(|p| with_suffix(p, ".bak")));
            out.append(&mut docs);
            walk(&internal.join("trash"), out)?;
            walk(&internal.join("history"), out)?;
            walk(&internal.join("history-trash"), out)
        }
        let flat = Self::flat_at(&root);
        let (mut pages, mut dirs): (Vec<PathBuf>, Vec<PathBuf>) = (vec![], vec![]);
        library_pages(&root, &mut pages, &mut dirs)?;
        let mut theirs: Vec<PathBuf> = vec![];
        for lib in &others {
            library_pages(lib, &mut theirs, &mut vec![])?;
        }
        // A top-level folder nested in this one, or holding it, shares pages with it (workspaces.md
        // 2.6): a page deleted or saved through that one has its copy in that one's 回收站 and history.
        let library = |d: &Path| d.join(INTERNAL).join("format.json").fs_is_file();
        let mut nested: Vec<PathBuf> = if flat {
            vec![]
        } else {
            dirs.drain(..).filter(|d| library(d)).collect()
        };
        if !flat {
            nested.extend(
                root.ancestors()
                    .skip(1)
                    .filter(|d| library(d))
                    .map(Path::to_path_buf),
            );
        }
        for lib in &nested {
            for sub in ["trash", "history", "history-trash"] {
                walk(&lib.join(INTERNAL).join(sub), &mut pages)?;
            }
        }
        for p in &outside {
            if p.fs_is_dir() {
                scan(p, &mut pages, &mut dirs)?
            } else if p.fs_is_file() {
                pages.push(p.clone())
            }
            // A 本机文件 deleted where it was is gone; with its folder gone too it may be on a disk not attached.
            else if !p.parent().is_some_and(|d| d.fs_is_dir()) {
                anyhow::bail!("{} cannot be reached", p.display())
            }
        }

        let listed = match crate::vfs::read_dir(Self::assets_in(&root)) {
            Ok(rd) => rd,
            // A library that never took an image has no asset folder: nothing to list.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(e.into()),
        };
        // An entry that cannot be read is skipped: it is then never offered.
        let mut sizes: Vec<(String, u64)> = vec![];
        for e in listed.flatten() {
            let Ok(meta) = e.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            let Some(name) = e.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            sizes.push((name, meta.len()));
        }
        // Read, one still only in iCloud would be downloaded (#406).
        if let Some(p) = pages
            .iter()
            .chain(&theirs)
            .find(|p| crate::vfs::is_dataless(p))
        {
            anyhow::bail!("{} is not downloaded from iCloud", p.display())
        }
        let mut used = std::collections::HashSet::new();
        // A name in another case or Unicode form still finds the file on a disk that folds them
        // (macOS, Windows): compared folded too, so such a picture is never offered (C04-12).
        fn fold(s: &str) -> String {
            use unicode_normalization::UnicodeNormalization as _;
            s.nfc().collect::<String>().to_lowercase()
        }
        let mut live_folded: HashSet<String> = HashSet::new();
        // An open editor's sources are paths (`.assets/a b.png`), already in the
        // form the block holds them; a name is what the asset folder lists.
        for src in &live {
            for written in [src.clone(), decoded(src)] {
                if let Some(name) = Path::new(&written).file_name().and_then(|n| n.to_str()) {
                    used.insert(name.to_string());
                    live_folded.insert(fold(name));
                }
            }
        }
        // Read each page once, marking the names it mentions, so a big history
        // costs one pass and the text is not all held at once. The text as it
        // is on disk is tried first; only when a name is not there is the
        // decoded copy made, once per page. Bytes that are not UTF-8 (a stray
        // `.DS_Store`) are replaced, which cannot hide a name that is.
        for (name, _) in &sizes {
            if live_folded.contains(&fold(name)) {
                used.insert(name.clone());
            }
        }
        pages.sort();
        pages.dedup();
        // What a page has to hold to use the file: its name, or, on another library's page, the
        // path to it through this folder.
        let through = match (
            root.file_name().and_then(|n| n.to_str()),
            Self::assets_in(&root).file_name().and_then(|n| n.to_str()),
        ) {
            (Some(lib), Some(assets)) => format!("{lib}/{assets}/"),
            _ => String::new(),
        };
        let needles = |before: &str| -> Vec<(String, String, String)> {
            sizes
                .iter()
                .map(|(name, _)| {
                    let written = format!("{before}{name}");
                    let folded = fold(&written);
                    (name.clone(), written, folded)
                })
                .collect()
        };
        let (own, far) = (needles(""), needles(&through));
        for (page, needles) in pages
            .iter()
            .map(|p| (p, &own))
            .chain(theirs.iter().map(|p| (p, &far)))
        {
            if sizes.iter().all(|(name, _)| used.contains(name)) {
                break;
            }
            if !page.fs_is_file() {
                if layout::placeholder(page).is_some_and(|p| p.fs_exists()) {
                    anyhow::bail!("{} is not downloaded from iCloud", page.display())
                }
                continue;
            }
            if page.to_string_lossy().ends_with(".icloud") {
                anyhow::bail!("{} is not downloaded from iCloud", page.display())
            }
            let bytes =
                crate::vfs::read(page).with_context(|| format!("reading {}", page.display()))?;
            let text = String::from_utf8_lossy(&bytes).into_owned();
            let mut loose: Option<String> = None;
            for (name, written, folded) in needles {
                if used.contains(name) || text.contains(written.as_str()) {
                    used.insert(name.clone());
                    continue;
                }
                // Decoded, then case- and form-folded: one copy per page, made only when needed.
                // A Windows path's separators read as the others do.
                let loose = loose.get_or_insert_with(|| fold(&decoded(&text)).replace('\\', "/"));
                if loose.contains(folded.as_str()) {
                    used.insert(name.clone());
                }
            }
        }
        sizes.retain(|(name, _)| !used.contains(name));
        sizes.sort();
        Ok(sizes)
    }

    /// Take the sweep's files out of the asset folder into
    /// `.delu/library/removed-assets/<date>/`, where the Finder can reach them:
    /// nothing is destroyed on the spot, so a picture the sweep got wrong can
    /// be dragged back by hand. A day's folder is cleared once it is older
    /// than the 回收站's own `TRASH_DAYS` — by its name, since a moved file
    /// keeps the time it was last written, which may be long before. A name
    /// with a path separator, a dot prefix or a vanished file is skipped, not
    /// a failure.
    pub fn remove_unused_assets(root: &Path, names: &[String]) -> usize {
        use crate::time::{civil, days_from_civil};
        let from = Self::assets_in(root);
        let internal = if Self::flat_at(root) {
            root.to_path_buf()
        } else {
            root.join(INTERNAL)
        };
        let gone = internal.join("removed-assets");
        let (y, m, d, ..) = civil(now());
        let today = days_from_civil(y, m, d);
        if let Ok(rd) = crate::vfs::read_dir(&gone) {
            for e in rd.flatten() {
                let Some(n) = e.file_name().to_str().map(str::to_string) else {
                    continue;
                };
                let p: Vec<u32> = n.split('-').map_while(|p| p.parse().ok()).collect();
                let &[y, m, d] = p.as_slice() else { continue };
                if e.file_type().is_ok_and(|t| t.fs_is_dir())
                    && days_from_civil(y as i64, m, d) + (TRASH_DAYS as i64) < today
                {
                    let _ = crate::vfs::remove_dir_all(e.path());
                }
            }
        }
        let gone = gone.join(format!("{y:04}-{m:02}-{d:02}"));
        let mut moved = 0;
        for name in names {
            if name.contains('/') || name.contains('\\') || name.starts_with('.') {
                continue;
            }
            let src = from.join(name);
            if !src.fs_is_file() {
                continue;
            }
            if crate::vfs::create_dir_all(&gone).is_err() {
                break;
            }
            // A second sweep the same day may offer a name this folder already holds.
            let (stem, ext) = name
                .rsplit_once('.')
                .map_or((name.as_str(), ""), |(s, e)| (s, e));
            let mut dst = gone.join(name);
            let mut n = 1;
            while crate::vfs::exists(&dst).unwrap_or(false) {
                n += 1;
                dst = gone.join(if ext.is_empty() {
                    format!("{stem} {n}")
                } else {
                    format!("{stem} {n}.{ext}")
                });
            }
            if crate::vfs::rename(&src, &dst).is_ok() {
                moved += 1
            }
        }
        moved
    }

    /// Whether `dir` holds a library, of this layout or an older one.
    pub fn is_library(dir: &Path) -> bool {
        dir.join(INTERNAL).join("format.json").fs_is_file() || migrate::legacy(dir)
    }

    /// The pointer to a library outside Documents; per user, never synced.
    pub fn location_file() -> PathBuf {
        crate::app_dirs::data_dir().join("library.json")
    }

    /// Use `root` for the rest of this run, and from now on unless
    /// `DELU_HOME` says otherwise. Only `OLD_DEFAULT_NAME` in Documents needs no pointer: every
    /// build looks there without one, and every other place is written down, `Delupad/notes`
    /// too, so an installed earlier build (which reads only this file) follows a rename
    /// rather than starting an empty library where the old one was.
    pub fn remember_dir(root: PathBuf) -> Result<()> {
        let file = Self::location_file();
        // Test runs (`DELU_HOME`, or a list of their own in `DELU_FOLDERS`) never move the real library.
        if std::env::var_os("DELU_HOME").is_some() || std::env::var_os("DELU_FOLDERS").is_some() {
        } else if Self::needs_no_pointer(&root, &Self::documents()) {
            let _ = crate::vfs::remove_file(&file);
        } else {
            if let Some(dir) = file.parent() {
                crate::vfs::create_dir_all(dir)?;
            }
            write_atomic(
                &file,
                &serde_json::to_vec_pretty(&Location { path: root.clone() })?,
            )?;
        }
        root_set(root);
        Ok(())
    }

    /// The library builds before top-level folders used (`legacy_dir`), moved to the
    /// new layout first when that needs no question (`migration_state` is
    /// `Silent`); a library that needs the user's consent opens as it is, in
    /// the old layout. Other top-level folders never move without asking (`open_top_folder`).
    pub fn open() -> Result<Self> {
        Self::open_library(Self::legacy_dir())
    }

    /// `open` for the library at `root`.
    pub fn open_library(root: PathBuf) -> Result<Self> {
        let key = library_key(&root);
        Self::open_library_as(root, &key)
    }

    /// `open_library` for top-level folder `key` (see `open_at_as`).
    pub fn open_library_as(root: PathBuf, key: &str) -> Result<Self> {
        Self::prune_backups(&root);
        let mut warnings = vec![];
        let failed = match Self::migration_state(&root) {
            MigrationState::Silent => migrate::run(&root, &mut warnings)
                .err()
                .map(|e| e.to_string()),
            _ => None,
        };
        let mut store = Self::open_at_as(root, key)?;
        store.warnings.extend(warnings.into_iter().chain(failed));
        Ok(store)
    }

    /// Whether the library at `root` needs moving to the new layout, and
    /// whether the user must agree first (it is synced, or used from another
    /// computer, or they went back to the old layout before).
    pub fn migration_state(root: &Path) -> MigrationState {
        migrate::state(root)
    }

    /// Move the library at `root` to the new layout (FORMAT 4), or leave it
    /// as it was on failure. The old layout is kept in `.delu/library/` as a backup.
    pub fn migrate(root: &Path) -> Result<MigrationReport> {
        let mut warnings = vec![];
        migrate::run(root, &mut warnings)
    }

    /// Go back to the layout from before the move: the backup returns, and what
    /// the new layout holds now is set aside in `.delu/library/` (not deleted).
    pub fn restore_backup(root: &Path) -> Result<RestoreReport> {
        migrate::restore(root)
    }

    /// Once per launch: count it, and remove a move's backup once it is 30
    /// days old and three launches have passed.
    pub fn prune_backups(root: &Path) {
        migrate::prune(root)
    }

    /// The backup of the old layout, while there is one.
    pub fn backup_dir(root: &Path) -> Option<PathBuf> {
        Some(root.join(INTERNAL).join(migrate::BACKUP)).filter(|p| p.fs_is_dir())
    }

    /// A top-level folder, as it is: one that is not there (an
    /// unplugged disk, renamed in the Finder) is an error, never made anew.
    /// A plain folder gets its `.delu/library/`; an old layout is not moved.
    pub fn open_top_folder(root: &Path) -> Result<Self> {
        Self::open_top_folder_as(root, &library_key(root))
    }

    /// `open_top_folder` for top-level folder `key` (see `open_at_as`).
    pub fn open_top_folder_as(root: &Path, key: &str) -> Result<Self> {
        anyhow::ensure!(root.fs_is_dir(), "Folder not found");
        Self::open_at_as(root.to_path_buf(), key)
    }

    /// The folders the library at `root` had opened in place (本机文件夹)
    /// before top-level folders: top-level folders of their own now.
    pub fn legacy_mounts(root: &Path) -> Vec<PathBuf> {
        let local: Local = reread(&local_file_for(root, &library_key(root))).unwrap_or_default();
        let mut v: Vec<PathBuf> = local
            .files
            .values()
            .filter(|m| m.folder.is_some() && m.parent.is_none())
            .filter_map(|m| m.path.as_deref().map(PathBuf::from))
            .collect();
        v.sort();
        v
    }

    /// The library's own id (`format.json`); empty in the old flat layout.
    pub fn library_id(&self) -> String {
        reread::<FormatMarker>(&self.internal().join("format.json"))
            .map(|m| m.id)
            .unwrap_or_default()
    }

    /// A new library id: this folder was copied whole from another top-level folder.
    pub fn renew_library_id(&self) -> Result<()> {
        if self.flat {
            return Ok(());
        }
        let path = self.internal().join("format.json");
        let m: FormatMarker = serde_json::from_slice(&crate::vfs::read(&path)?)?;
        write_atomic(
            &path,
            &serde_json::to_vec_pretty(&FormatMarker {
                format: m.format,
                id: uuid::Uuid::new_v4().to_string(),
            })?,
        )
    }

    /// The folder this library is.
    pub fn top_dir(&self) -> &Path {
        &self.top_dir
    }

    /// Whether `id` is in this library's 回收站, as the disk has it: a
    /// writer of its own (`tree_writer`) may have put it there meanwhile.
    pub fn trashed(&mut self, id: &str) -> bool {
        if !self.trash.contains_key(id) {
            if self.v6 {
                let m = meta::cached(
                    &self.top_dir,
                    &self.me.id,
                    &self.merged.borrow(),
                    &mut vec![],
                );
                self.trash = m
                    .trash()
                    .iter()
                    .filter(|(id, _)| safe_entry_id(id))
                    .filter_map(|(k, v)| Some((k.clone(), meta::trashed_of(v)?)))
                    .collect();
            } else if let Some(t) = reread(&self.trash_index_file()) {
                self.trash = checked_trash(t);
            }
        }
        self.trash.contains_key(id)
    }

    /// Whether `id` is one of this library's documents or folders.
    pub fn has(&self, id: &str) -> bool {
        self.index.contains_key(id)
    }

    /// Every id this library hands out, for `TopFolders` to tell its folders apart.
    pub fn ids(&self) -> impl Iterator<Item = &String> {
        self.index.keys()
    }

    /// Whether the library holds any document (a page or an attachment): a first run
    /// checks it before seeding the tutorial into an empty library. From the index, so
    /// no note is read.
    pub fn has_documents(&self) -> bool {
        self.index.values().any(|m| m.folder.is_none())
    }

    /// New ids for entries whose ids another top-level folder already uses: a folder
    /// copied whole, `.delu/library/` and all, would otherwise share them. Nothing in
    /// a file names an id, so only the index changes.
    pub fn rekey(&mut self, taken: &HashSet<String>) -> Result<()> {
        let clash: Vec<String> = self
            .index
            .keys()
            .filter(|k| taken.contains(*k))
            .cloned()
            .collect();
        if clash.is_empty() {
            return Ok(());
        }
        let _lock = self.begin_write()?;
        for old in clash {
            let Some(m) = self.index.remove(&old) else {
                continue;
            };
            self.index.insert(uuid::Uuid::new_v4().to_string(), m);
        }
        derive_tree(&mut self.index);
        self.save_index()
    }

    /// Open the library at `root` in the layout it has; never moves it.
    /// FORMAT 4 becomes 5 on opening unless it is in a synced folder, where
    /// another computer may still run a build that cannot read 5 (sync.md 3.3):
    /// it stays 4 until the user agrees.
    pub fn open_at(root: PathBuf) -> Result<Self> {
        let key = library_key(&root);
        Self::open_at_as(root, &key)
    }

    /// `open_at` for top-level folder `key`: what this computer keeps about it
    /// (最近打开, parse cache, recovery copies) is named by the key, which
    /// stays when the folder is renamed. What builds before it kept by path
    /// is taken over the first time (`adopt_path_data`).
    pub fn open_at_as(root: PathBuf, key: &str) -> Result<Self> {
        Self::open_as(root, key, device())
    }

    /// `open_at` for tools beside the app (the `delu` CLI): copies left by
    /// a crash stay for the app to restore and report.
    pub fn open_for_tools(root: PathBuf) -> Result<Self> {
        let key = library_key(&root);
        Self::open_for_tools_as(root, &key)
    }

    /// `open_for_tools` for top-level folder `key` (see `open_at_as`).
    pub fn open_for_tools_as(root: PathBuf, key: &str) -> Result<Self> {
        Self::open_with(root, key, device(), false)
    }

    /// `open_at_as`, writing as device `me` (tests play several devices).
    pub(crate) fn open_as(root: PathBuf, key: &str, me: Device) -> Result<Self> {
        Self::open_with(root, key, me, true)
    }

    fn open_with(root: PathBuf, key: &str, me: Device, recover: bool) -> Result<Self> {
        crate::vfs::create_dir_all(&root)?;
        Self::adopt_path_data(&root, key);
        let mut warnings = vec![];
        let internal = root.join(INTERNAL);
        let marker = internal.join("format.json");
        let flat = Self::flat_at(&root);
        if flat {
            let format = reread::<FormatMarker>(&root.join("format.json")).map_or(0, |m| m.format);
            anyhow::ensure!(
                format <= FORMAT,
                "This library was created by a newer version of Delupad; please upgrade before opening it"
            );
            if !root.join("format.json").fs_exists() {
                write_atomic(
                    &root.join("format.json"),
                    &serde_json::to_vec_pretty(&FormatMarker {
                        format,
                        id: String::new(),
                    })?,
                )?;
            }
        } else if hold_dataless(&marker) {
            // Still only in iCloud: opened as the layout on disk says, and
            // nothing that would rewrite it (moving on, a new id) runs now.
            warnings.push(not_downloaded("format.json"));
        } else {
            // Only a marker that is not there makes a new library. One that cannot be read or does
            // not parse (a sync conflict, an empty file) is never stamped over: that would skip the
            // newer-build refusal and the upgrade, and change the library's id and lock (C04-11).
            let found = match crate::vfs::read(&marker) {
                Ok(b) => Some(serde_json::from_slice::<FormatMarker>(&b).map_err(|e| {
                    anyhow::anyhow!(
                        "The library's format file is damaged and was not opened: {} ({e})",
                        marker.display()
                    )
                })?),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => {
                    return Err(anyhow::anyhow!(
                        "Could not read the library's format file: {} ({e})",
                        marker.display()
                    ));
                }
            };
            match found {
                Some(m) if m.format > FORMAT => {
                    anyhow::bail!(
                        "This library was created by a newer version of Delupad; please upgrade before opening it"
                    )
                }
                // Moved to the new layout; what was left of the old one is set aside.
                Some(m) => {
                    // Only what an old library left (its own top-level marker, FORMAT 3 or older)
                    // is set aside: a folder of the user's that happens to be named `docs` beside an
                    // `index.json` of theirs is not one (C05-01; `migrate::legacy` is loose).
                    if migrate::legacy(&root)
                        && reread::<FormatMarker>(&root.join("format.json"))
                            .is_some_and(|old| old.format <= 3)
                    {
                        migrate::finish(&root, &mut warnings);
                    }
                    if m.id.is_empty() {
                        let _ = write_atomic(
                            &marker,
                            &serde_json::to_vec_pretty(&FormatMarker {
                                format: m.format,
                                id: uuid::Uuid::new_v4().to_string(),
                            })?,
                        );
                    }
                    if m.format < Self::newest()
                        && sync_of(&root) == SyncService::Local
                        && let Err(e) = Self::upgrade_meta(&root, &me, &mut warnings)
                    {
                        warnings.push(format!("Could not upgrade the note index: {e}"));
                    }
                }
                None => {
                    crate::vfs::create_dir_all(&internal)?;
                    let format = Self::newest();
                    write_atomic(
                        &marker,
                        &serde_json::to_vec_pretty(&FormatMarker {
                            format,
                            id: uuid::Uuid::new_v4().to_string(),
                        })?,
                    )?;
                    // A vault already in git keeps Delupad's local files out of it; once, so the person's edits stay.
                    let ignore = internal.join(".gitignore");
                    if !ignore.fs_exists() {
                        let _ = write_atomic(&ignore, delu_annot::library_gitignore().as_bytes());
                    }
                }
            }
        }
        if !flat
            && !crate::vfs::is_dataless(&marker)
            && Self::format_at(&root) >= 6
            && let Err(e) = Self::tend_meta(&root, &me, key, &mut warnings)
        {
            warnings.push(format!("Could not clean up the note index: {e}"));
        }
        let base = if flat { root.clone() } else { internal.clone() };
        let trash = checked_trash(load_json(
            &base.join("trash").join("index.json"),
            "Trash index",
            &mut warnings,
        ));
        let v5 = !flat && Self::format_at(&root) >= 5;
        let v6 = v5 && Self::format_at(&root) >= 6;
        let (log_homes, log_quotes) = across::scan_log_homes(&root);
        let evidence = across::read_evidence_index(&root);
        let mut store = Store {
            file_changes: vec![],
            top_dir: root,
            index: HashMap::new(),
            foreign: DiskIndex::new(),
            trash,
            flat,
            warnings,
            loaded: Default::default(),
            opened: Default::default(),
            written: Default::default(),
            titled: Default::default(),
            copied: Default::default(),
            parsed: ParsedMap::default(),
            not_utf8: HashMap::new(),
            not_utf8_list: vec![],
            reserved_ids: HashMap::new(),
            settled_lens: HashMap::new(),
            log_homes,
            log_quotes,
            evidence,
            not_utf8_due: false,
            checked: HashMap::new(),
            written_stamp: std::cell::RefCell::new(HashMap::new()),
            inodes: Default::default(),
            inodes_due: Default::default(),
            writes: Default::default(),
            batch: Default::default(),
            view: Default::default(),
            v5,
            me,
            clock: Default::default(),
            seen: Default::default(),
            merged: Default::default(),
            key: key.to_string(),
            place_by_hand: true,
            v6,
            seen_trash: Default::default(),
            found: Default::default(),
            purging: Default::default(),
            synced: Default::default(),
            name_later: Default::default(),
            here: Default::default(),
            clean_due: None,
            gates: Default::default(),
            save_job: None,
            ledger: Default::default(),
            relinked: Default::default(),
            rewrites: None,
            relink_turn: Default::default(),
            deferring: false,
            slim: false,
            v4_stars: Default::default(),
        };
        if flat {
            store.index = load_json(&base.join("index.json"), "Note index", &mut store.warnings);
            store.index.retain(|id, _| safe_entry_id(id));
            store.index.values_mut().for_each(Meta::take_star);
            store.flat_folders()?;
        } else if v5 {
            let mut warnings = vec![];
            if v6 {
                store.here = meta::Here::read(&store.top_dir, key, &store.me.id);
                let due = meta::now_ms().saturating_sub(store.here.cleaned) >= meta::DAY_MS;
                store.clean_due = (due && !crate::vfs::is_dataless(&marker)).then_some(false);
            }
            store.load_meta(&mut warnings);
            store.mark_synced(true, HashSet::new());
            store.warnings.extend(warnings);
            store.load_parsed();
        } else {
            let disk: DiskIndex = load_json(
                &internal.join("index.json"),
                "Note index",
                &mut store.warnings,
            );
            let local = store.read_local();
            store.index = store.from_disk(&disk, &local);
            store.foreign = foreign_of(&disk);
            store.load_parsed();
        }
        if !flat {
            store.inodes = crate::file_ids::load(&store.inodes_file());
        }
        if recover && let Ok(entries) = crate::vfs::read_dir(store.recovery_dir()) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().is_none_or(|x| x != "xml") {
                    continue;
                }
                let restored = (|| -> Result<()> {
                    let mut doc = docxml::parse(&crate::vfs::read_to_string(&path)?)?;
                    doc.title = crate::model::RichText::plain(format!(
                        "{} (recovered copy)",
                        doc.title.text
                    ));
                    // A copy of one note is named by its id, so a Markdown note comes back as one.
                    let from_markdown = path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .is_some_and(|id| store.is_markdown(id));
                    store.create_copy(&doc, from_markdown, None)?;
                    crate::vfs::remove_file(&path)?;
                    Ok(())
                })();
                store.warnings.push(match restored {
                    Ok(()) => {
                        "Recovered an unsaved note copy left over from the last session".into()
                    }
                    Err(e) => format!("The recovered copy is still at {}: {e}", path.display()),
                });
            }
        }
        if recover {
            // A move to another top-level folder that a crash cut short:
            // resolve it from its journal before anything lists the tops.
            // Settling left-behind logs is NOT done here: it runs in slices
            // from the repair sweep, so opening never waits on a backlog.
            store.recover_move_journal();
        }
        Ok(store)
    }

    /// FORMAT 4 → 5 under the locks a FORMAT 4 write takes: a copy opening
    /// the top-level folder at the same time waits, then finds it done.
    fn upgrade_meta(root: &Path, me: &Device, warnings: &mut Vec<String>) -> Result<()> {
        let _locks = WriteLock(vec![
            lock_file(&lock_path_at(root))?,
            lock_file(&root.join(INTERNAL).join(".lock"))?,
        ]);
        if Self::format_at(root) < 5 {
            meta::upgrade(root, me, warnings)?;
        }
        if Self::format_at(root) == 5 && Self::newest() >= 6 {
            meta::upgrade6(root, me, warnings)?;
        }
        Ok(())
    }

    /// FORMAT 6, under the write lock: this device's metadata from one whole
    /// file (as the development builds wrote it) to shards (sync.md 3.3).
    fn tend_meta(root: &Path, me: &Device, key: &str, warnings: &mut Vec<String>) -> Result<()> {
        if !meta::needs_shards(root, &me.id) {
            return Ok(());
        }
        let _lock = WriteLock(vec![lock_file(&lock_path_at(root))?]);
        if meta::to_shards(root, me, warnings)? {
            let mut here = meta::Here::read(root, key, &me.id);
            here.converted = meta::now_ms();
            here.save(root, key, &me.id)?;
        }
        Ok(())
    }

    /// FORMAT 6's daily clean-up (sync.md 3.3), under the write lock: this
    /// device's shards cleaned, and its `.single` copy removed once 30 days
    /// are up. About 30 ms for 15,000 entries, so `list` does it, not opening.
    fn clean_meta(&mut self) -> Result<()> {
        let _lock = WriteLock(self.lock_files(self.v5)?);
        meta::clean_all(&self.top_dir, &self.me, &mut self.warnings)?;
        meta::tend_single(&self.top_dir, &self.me.id, &mut self.here)?;
        self.here.cleaned = meta::now_ms();
        self.here.save(&self.top_dir, &self.key, &self.me.id)
    }

    /// The format a library is moved to on opening: `FORMAT`, unless a test
    /// keeps it at an older one (as a synced folder would).
    fn newest() -> u32 {
        if tests::STAY_4.with(|k| k.get()) {
            4
        } else if tests::STAY_5.with(|k| k.get()) {
            5
        } else {
            FORMAT
        }
    }

    /// The format `root`'s `.delu/library/format.json` names (0: none).
    /// One still only in iCloud: 5 when the per-device index folder is
    /// there, else 4 (the formats with a `.delu/library/`).
    fn format_at(root: &Path) -> u32 {
        let marker = root.join(INTERNAL).join("format.json");
        // 5, not 6, when it cannot tell: a write checks the marker again and stops.
        if crate::vfs::is_dataless(&marker) {
            return if meta::dir(root).fs_is_dir() { 5 } else { 4 };
        }
        reread::<FormatMarker>(&marker).map_or(0, |m| m.format)
    }

    /// FORMAT 5: the index from every device's file (sync.md 3.3). Entries
    /// whose files are not here (yet) come along and `list` passes them over.
    fn load_meta(&mut self, warnings: &mut Vec<String>) {
        #[cfg(test)]
        META_LOADS.with(|n| n.set(n.get() + 1));
        meta::refresh(&self.top_dir, &self.me.id, self.merged.get_mut(), warnings);
        let merged = std::mem::take(self.merged.get_mut());
        self.clock.set(self.clock.get().max(merged.max));
        let mut disk = merged.disk_index();
        self.foreign = foreign_of(&disk);
        disk.retain(|k, _| listed(k));
        let local = self.read_local();
        self.index = self.from_disk(&disk, &local);
        disk.extend(self.foreign.clone());
        let mut seen = meta::by_id(&disk);
        if self.v6 {
            // As the keys were read: `to_ranks` kept their order, so none changes here.
            meta::to_keys(&mut seen, &merged.keys());
            let trash = merged.trash();
            self.trash = trash
                .iter()
                .filter(|(id, _)| safe_entry_id(id))
                .filter_map(|(id, v)| Some((id.clone(), meta::trashed_of(v)?)))
                .collect();
            *self.seen_trash.get_mut() = trash.into_iter().collect();
        }
        *self.seen.get_mut() = seen;
        *self.merged.get_mut() = merged;
        let mut index = std::mem::take(&mut self.index);
        self.date_pins(&mut index);
        self.index = index;
    }

    /// When each pin without a `pin_order` was made (`Meta::pinned_at`), so 置顶 lists them newest
    /// first as before: an older build's 收藏时间 (on disk still, or in the FORMAT 4 index this
    /// library was upgraded from, 0.1.14's), else the stamp of its `pinned`. Pins 0.1.14 had share
    /// the upgrade's stamp, later than any 收藏时间 then: they come first, the former 收藏 after.
    fn date_pins(&self, index: &mut HashMap<String, Meta>) {
        // the placed too: one put back where it was by 撤销 is placed by it again
        let undated = |m: &Meta| m.pinned && m.pinned_at == 0;
        if !index.values().any(undated) {
            return;
        }
        let merged = self.merged.borrow();
        let none = HashMap::new();
        let stars = if !index.values().any(|m| undated(m) && m.pin_order.is_none()) {
            self.v4_stars.get().unwrap_or(&none)
        } else {
            self.v4_stars.get_or_init(|| {
                let disk: DiskIndex =
                    reread(&self.top_dir.join(INTERNAL).join("index.json.v4")).unwrap_or_default();
                disk.into_iter()
                    .filter(|(_, a)| a.starred > 0 && !a.pinned)
                    .map(|(k, a)| {
                        (
                            if a.id.is_empty() {
                                meta::path_id(&k)
                            } else {
                                a.id
                            },
                            a.starred,
                        )
                    })
                    .collect()
            })
        };
        for (id, m) in index.iter_mut().filter(|(_, m)| undated(m)) {
            m.pinned_at = stars
                .get(id)
                .copied()
                .or_else(|| merged.items.get(id)?.get("pinned").map(|w| w.ts))
                .unwrap_or(0);
        }
    }

    /// Whether `load_meta` has nothing to take in: no device file changed
    /// and memory is as the disk was last read or written (`Synced`).
    fn meta_held(&mut self) -> bool {
        let read = meta::refresh(
            &self.top_dir,
            &self.me.id,
            self.merged.get_mut(),
            &mut vec![],
        );
        let held = !read && self.synced.borrow().as_ref().is_some_and(|s| self.holds(s));
        #[cfg(test)]
        if held {
            self.check_held();
        }
        held
    }

    /// Whether memory is still as `s` found it (`Synced`).
    /// An entry left out whose file has arrived is read in again, so the file
    /// keeps what its device set.
    fn holds(&self, s: &Synced) -> bool {
        s.read == self.merged.borrow().read
            && meta::still(&self.local_file(), &s.local)
            && s.index == self.index
            && s.foreign == self.foreign
            && s.trash == self.trash
            && !s
                .absent
                .iter()
                .any(|k| self.abs(k.trim_end_matches('/')).fs_exists())
    }

    /// `holds` checked against reading everything again: the same entries by
    /// path, in the same order in each folder (reading numbers places 1, 2 …).
    #[cfg(test)]
    fn check_held(&self) {
        // (second review: the random test goes on past a held index that differs, to check words.)
        if NO_HELD_CHECK.get() {
            return;
        }
        let merged = self.merged.borrow();
        let mut disk = merged.disk_index();
        let absent = self
            .synced
            .borrow()
            .as_ref()
            .map(|s| s.absent.clone())
            .unwrap_or_default();
        disk.retain(|k, _| listed(k) && !absent.contains(k));
        let mut fresh = self.from_disk(&disk, &self.read_local());
        drop(merged);
        self.date_pins(&mut fresh);
        // `begin_write` puts back the times not written yet either way.
        for (id, t) in &self.view.borrow().opened {
            if let Some(m) = fresh.get_mut(id) {
                m.opened = m.opened.max(*t);
            }
        }
        // Our clock and the file's own birth may fall on either side of a second.
        for (id, m) in &mut fresh {
            if let Some(held) = self.index.get(id)
                && held.created.abs_diff(m.created) <= 1
            {
                m.created = held.created;
            }
        }
        let shape = |index: &HashMap<String, Meta>| {
            let key = |m: &Meta| {
                if m.folder.is_some() {
                    format!("{}/", m.rel)
                } else {
                    m.rel.clone()
                }
            };
            let path_of = |id: &Option<String>| id.as_ref().and_then(|p| index.get(p)).map(key);
            let mut rows: Vec<(String, Option<String>, Meta)> = index
                .values()
                .filter(|m| !m.local())
                .map(|m| (key(m), path_of(&m.parent), m.clone()))
                .collect();
            rows.sort_by(|a, b| {
                (&a.1, a.2.top_order.unwrap_or(0), a.2.order, &a.0).cmp(&(
                    &b.1,
                    b.2.top_order.unwrap_or(0),
                    b.2.order,
                    &b.0,
                ))
            });
            let mut place: HashMap<Option<String>, u64> = HashMap::new();
            rows.into_iter()
                .map(|(k, parent, mut m)| {
                    let n = place.entry(parent.clone()).or_default();
                    *n += 1;
                    let placed = m.top_order.is_some() || m.order > 0;
                    (m.top_order, m.order, m.parent) = (None, if placed { *n } else { 0 }, None);
                    // made here or read back: either is when it was pinned, give or take the write
                    m.pinned_at = 0;
                    (k, (parent, m))
                })
                .collect::<BTreeMap<_, _>>()
        };
        assert_eq!(
            shape(&self.index),
            shape(&fresh),
            "load_meta skipped, but reading again differs"
        );
    }

    /// Memory and the disk agree now, but for `absent` (`Synced`): `whole`
    /// after reading, not after writing.
    fn mark_synced(&self, whole: bool, absent: HashSet<String>) {
        let read = self.merged.borrow().read;
        *self.synced.borrow_mut() = Some(Synced {
            read,
            local: self.local_stamp(),
            index: self.index.clone(),
            foreign: self.foreign.clone(),
            trash: self.trash.clone(),
            whole,
            absent,
        });
    }

    /// This computer's file just written from memory: memory still holds what the disk says.
    fn local_written(&self) {
        if let Some(s) = self.synced.borrow_mut().as_mut() {
            s.local = self.local_stamp();
        }
    }

    /// This computer's file about the library as `meta::files` sees a device file.
    fn local_stamp(&self) -> Option<meta::Seen> {
        meta::seen_now(&self.local_file())
    }

    /// FORMAT 5's `save_index`: what changed since the index was read,
    /// stamped as this device's.
    fn save_meta(&self) -> Result<()> {
        // Not known again until written.
        let synced = self.synced.borrow_mut().take();
        // Written or not, what `list` left out stays out (`seen` has none of it).
        let absent = synced
            .as_ref()
            .map(|s| s.absent.clone())
            .unwrap_or_default();
        let (now, gone, changes) = match synced
            .as_ref()
            .filter(|s| !s.whole && s.foreign == self.foreign)
        {
            Some(s) => self.meta_changes(s),
            None => {
                let now = self.meta_now();
                let changes = meta::diff(&self.seen.borrow(), &now);
                (now, None, changes)
            }
        };
        #[cfg(test)]
        if let Some(gone) = &gone {
            // The part has to come out as the whole would.
            let whole = self.meta_now();
            assert_eq!(
                changes,
                meta::diff(&self.seen.borrow(), &whole),
                "incremental save_meta"
            );
            let mut seen = self.seen.borrow().clone();
            if !changes.is_empty() {
                for id in gone {
                    seen.remove(id);
                }
                seen.extend(now.clone());
            }
            assert!(changes.is_empty() || seen == whole, "incremental seen");
        }
        if !changes.is_empty() {
            let read = self.merged.borrow().read;
            let written: Vec<String> = changes.iter().map(|c| c.0.clone()).collect();
            meta::commit_found(
                &self.top_dir,
                &self.me,
                &self.clock,
                &mut self.merged.borrow_mut(),
                changes,
                &self.found.borrow(),
                &mut vec![],
            )?;
            let mut found = self.found.borrow_mut();
            for id in written {
                found.remove(&id);
            }
            drop(found);
            let mut seen = self.seen.borrow_mut();
            match gone {
                Some(gone) => {
                    for id in gone {
                        seen.remove(&id);
                    }
                    seen.extend(now);
                }
                None => *seen = now,
            }
            drop(seen);
            // Read again on the way (another device wrote meanwhile): `load_meta` takes it in.
            if self.merged.borrow().read != read {
                return self.save_local(&self.local_state());
            }
        }
        self.save_local(&self.local_state())?;
        self.mark_synced(false, absent);
        Ok(())
    }

    /// What the index says now, by id, as the device files keep it.
    fn meta_now(&self) -> HashMap<String, BTreeMap<String, serde_json::Value>> {
        let mut now = meta::by_id(&self.disk_index());
        // FORMAT 6: ranks back to keys, a new one only for what moved.
        if self.v6 {
            meta::to_keys(&mut now, &meta::keys_of(&self.seen.borrow()));
        }
        now
    }

    /// `meta_now` and its `diff` from `seen` for only what changed since `s`
    /// was written, and the folders it left or went to: every other entry
    /// is as `seen` has it. Returns the entries worked out, those of them to
    /// leave `seen`, and the changes.
    #[allow(clippy::type_complexity)]
    fn meta_changes(
        &self,
        s: &Synced,
    ) -> (
        HashMap<String, BTreeMap<String, serde_json::Value>>,
        Option<Vec<String>>,
        Vec<(String, String, serde_json::Value)>,
    ) {
        let key = |m: &Meta| {
            if m.folder.is_some() {
                format!("{}/", m.rel)
            } else {
                m.rel.clone()
            }
        };
        let changed: HashSet<&str> = self
            .index
            .iter()
            .filter(|(id, m)| s.index.get(*id) != Some(*m))
            .map(|(id, _)| id.as_str())
            .chain(
                s.index
                    .keys()
                    .filter(|id| !self.index.contains_key(*id))
                    .map(String::as_str),
            )
            .collect();
        if changed.is_empty() {
            return (HashMap::new(), Some(vec![]), vec![]);
        }
        let seen = self.seen.borrow();
        let path_seen = |id: &str| {
            seen.get(id)
                .and_then(|f| f.get("path"))
                .and_then(|v| v.as_str())
                .map(str::to_string)
        };
        // The folders whose pages are placed anew: where each changed one was and is.
        let mut folders: HashSet<String> = HashSet::new();
        for id in &changed {
            if let Some(m) = self.index.get(*id) {
                folders.insert(meta::parent_of(&key(m)).to_string());
            }
            if let Some(p) = path_seen(id) {
                folders.insert(meta::parent_of(&p).to_string());
            }
        }
        let inside = |k: &str| folders.contains(meta::parent_of(k));
        // `disk_index` for those entries, in the order it takes them (the same one wins a shared path).
        let mut disk: DiskIndex = self
            .index
            .iter()
            .filter(|(_, m)| !m.local() && !m.rel.is_empty())
            .filter(|(id, m)| changed.contains(id.as_str()) || inside(&key(m)))
            .map(|(id, m)| (key(m), Attached::of(id, m)))
            .collect();
        for (k, a) in self.foreign.iter().filter(|(k, _)| inside(k)) {
            disk.entry(k.clone()).or_insert_with(|| a.clone());
        }
        let mut now = meta::by_id(&disk);
        if self.v6 {
            let keys: HashMap<String, BTreeMap<String, serde_json::Value>> = now
                .keys()
                .filter_map(|id| Some((id.clone(), seen.get(id)?.clone())))
                .collect();
            meta::to_keys(&mut now, &meta::keys_of(&keys));
        }
        // What `seen` had there, and what changed wherever it is now.
        let before: HashMap<String, BTreeMap<String, serde_json::Value>> = seen
            .iter()
            .filter(|(id, f)| {
                now.contains_key(*id)
                    || changed.contains(id.as_str())
                    || f.get("path").and_then(|v| v.as_str()).is_some_and(inside)
            })
            .map(|(id, f)| (id.clone(), f.clone()))
            .collect();
        let gone = before
            .keys()
            .filter(|id| !now.contains_key(*id))
            .cloned()
            .collect();
        let changes = meta::diff(&before, &now);
        (now, Some(gone), changes)
    }

    /// Where the library keeps its own files: `.delu/library/`, the top in the old layout.
    /// 版本历史 lives in `.delu/library/` in either layout, so a library that has
    /// not moved to folders yet never grows a visible `history/` folder.
    fn history_base(&self) -> PathBuf {
        self.top_dir.join(INTERNAL)
    }
    fn internal(&self) -> PathBuf {
        if self.flat {
            self.top_dir.clone()
        } else {
            self.top_dir.join(INTERNAL)
        }
    }
    fn index_file(&self) -> PathBuf {
        self.internal().join("index.json")
    }
    fn trash_index_file(&self) -> PathBuf {
        self.internal().join("trash").join("index.json")
    }
    fn local_file(&self) -> PathBuf {
        local_file_for(&self.top_dir, &self.key)
    }
    fn lock_path(&self) -> PathBuf {
        lock_path_at(&self.top_dir)
    }

    /// The write locks, this computer's first. Before FORMAT 5 older builds,
    /// which may have the library open too, lock `.delu/library/.lock` (the top's
    /// `.lock` in the old layout), so that one is held as well; FORMAT 5,
    /// which they cannot open, no longer makes it.
    fn lock_files(&self, v5: bool) -> Result<Vec<crate::vfs::File>> {
        let mut held = loop {
            let path = self.lock_path();
            let f = lock_file(&path)?;
            // A new library id meanwhile (`renew_library_id`): take the new one's.
            if self.lock_path() == path {
                break vec![f];
            }
            let _ = f.unlock();
        };
        if !v5 {
            held.push(lock_file(&self.internal().join(".lock"))?);
        }
        Ok(held)
    }

    /// The name this computer's data about the library goes by.
    pub fn key(&self) -> &str {
        &self.key
    }
    /// See `place_by_hand`: false while the window sorts automatically.
    pub fn set_place_by_hand(&mut self, on: bool) {
        self.place_by_hand = on;
    }

    /// The devices that write this top-level folder's metadata (FORMAT 5), the latest
    /// writer first; for 移除已停用的设备. Empty before FORMAT 5.
    pub fn devices(&self) -> Vec<DeviceInfo> {
        if self.v5 {
            meta::devices(&self.top_dir)
        } else {
            vec![]
        }
    }

    /// 移除已停用的设备: device `id`'s fields that still win become this
    /// device's, stamps unchanged, and its file goes; the merged view stays
    /// as it was. This device cannot remove itself.
    pub fn retire_device(&mut self, id: &str) -> Result<()> {
        anyhow::ensure!(
            self.v5,
            "This library doesn't record per-device metadata yet"
        );
        anyhow::ensure!(id != self.me.id, "Cannot remove this device");
        let _lock = self.begin_write()?;
        *self.merged.get_mut() = meta::retire(&self.top_dir, &self.me, id, &mut vec![])?;
        let before = std::mem::take(&mut self.index);
        self.load_meta(&mut vec![]);
        if self.reclaim_open(before) {
            *self.synced.get_mut() = None;
        } else {
            self.mark_synced(true, HashSet::new());
        }
        Ok(())
    }

    /// Copy the file at `src` into the library's attachments (sync.md 2.5),
    /// named by a new UUID with `src`'s extension, so two devices inserting a
    /// `截图.png` each never meet. Returns its path in the library
    /// (`.assets/<uuid>.png`); the original name is the caller's to keep in `name=`.
    pub fn import_attachment(&self, src: &Path) -> Result<String> {
        anyhow::ensure!(
            src.fs_is_file(),
            "Could not find the file to import: {}",
            src.display()
        );
        let dir = Self::assets_in(&self.top_dir);
        let ext = src.extension().and_then(|e| e.to_str()).filter(|e| {
            !e.is_empty() && e.len() <= 16 && e.chars().all(|c| c.is_ascii_alphanumeric())
        });
        let name = match ext {
            Some(e) => format!("{}.{e}", uuid::Uuid::new_v4()),
            None => uuid::Uuid::new_v4().to_string(),
        };
        crate::vfs::create_dir_all(&dir)?;
        copy_synced(src, &dir.join(&name))?;
        Ok(format!(
            "{}/{name}",
            dir.file_name().unwrap_or_default().to_string_lossy()
        ))
    }

    /// This computer's data about `root` named by its path (builds before
    /// folder keys) goes by `key` from now on, unless `key` has some already.
    /// 最近打开 is copied, so an older build still finds it; recovery copies
    /// move (they would come back twice), and so does the parse cache.
    fn adopt_path_data(root: &Path, key: &str) {
        // By path as builds before folder keys named it, and as builds before a stable hash did.
        for old in [library_key(root), legacy_library_key(root)] {
            if old == key {
                continue;
            }
            let (from, to) = (local_file_for(root, &old), local_file_for(root, key));
            if from.fs_is_file() && !to.fs_exists() {
                let _ = crate::vfs::copy(&from, &to);
            }
            for (from, to) in [
                (parsed_cache_path(root, &old), parsed_cache_path(root, key)),
                (recovery_dir_for(&old), recovery_dir_for(key)),
            ] {
                if from.fs_exists() && !to.fs_exists() {
                    let _ = crate::vfs::rename(&from, &to);
                }
            }
        }
    }

    /// The folder was renamed or moved (重命名): the same library at
    /// `root` now. Ids, the key and what is in memory stay; call between
    /// writes, after `flush_view_state`.
    pub fn moved_to(&mut self, root: PathBuf) {
        self.top_dir = root;
        // A writer begun at the old path (a listing) lists a folder no longer there: not taken over.
        self.writes.set(self.writes.get() + 1);
    }

    /// A relative path in the library as a path on disk.
    fn abs(&self, rel: &str) -> PathBuf {
        let mut p = self.top_dir.clone();
        for part in rel.split('/').filter(|s| !s.is_empty()) {
            p.push(part);
        }
        p
    }

    fn read_local(&self) -> Local {
        reread(&self.local_file()).unwrap_or_default()
    }

    /// The in-memory index from `.delu/library/index.json` and this computer's state.
    /// Folders without an entry of their own (made in the Finder) get one.
    fn from_disk(&self, disk: &DiskIndex, local: &Local) -> HashMap<String, Meta> {
        let mut index: HashMap<String, Meta> = HashMap::new();
        let mut folders: HashSet<String> = HashSet::new();
        for (key, a) in disk {
            let folder = key.ends_with('/');
            let rel = key.trim_end_matches('/');
            if !listed(key) {
                continue;
            }
            if folder && !folders.insert(rel.to_string()) {
                continue;
            }
            let id = if !safe_entry_id(&a.id)
                || index.contains_key(&a.id)
                || local.files.contains_key(&a.id)
            {
                uuid::Uuid::new_v4().to_string()
            } else {
                a.id.clone()
            };
            let mut m = a.meta();
            m.rel = rel.to_string();
            if folder {
                m.folder = Some(String::new());
            }
            m.opened = local.opened.get(&id).copied().unwrap_or(0);
            index.insert(id, m);
        }
        let rels: Vec<String> = index.values().map(|m| m.rel.clone()).collect();
        let mut met: Vec<&str> = Vec::new();
        for rel in &rels {
            let mut up = parent_rel(rel);
            while !up.is_empty() {
                if folders.insert(up.to_string()) {
                    met.push(up);
                }
                up = parent_rel(up);
            }
        }
        // New ids, handed out in name order: folders with one time on the disk stand by id.
        met.sort_unstable();
        let mut ids: Vec<String> = met
            .iter()
            .map(|_| uuid::Uuid::new_v4().to_string())
            .collect();
        ids.sort_unstable();
        for (up, id) in met.into_iter().zip(ids) {
            // Its own time on the disk, as `list` gives the folders it finds: with the clock,
            // those met here would stand in a chance order.
            let t = crate::vfs::metadata(self.abs(up))
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or_else(now, |d| d.as_secs());
            index.insert(
                id,
                Meta {
                    folder: Some(String::new()),
                    rel: up.to_string(),
                    created: t,
                    modified: t,
                    ..Default::default()
                },
            );
        }
        derive_tree(&mut index);
        for (id, m) in &local.files {
            // Folders opened in place before top-level folders are top-level folders of their own now.
            if !safe_entry_id(id)
                || index.contains_key(id)
                || m.path.is_none()
                || m.folder.is_some()
                || m.parent.is_some()
            {
                continue;
            }
            let mut m = m.clone();
            m.take_star();
            m.opened = local.opened.get(id).copied().unwrap_or(m.opened);
            index.insert(id.clone(), m);
        }
        index
    }

    /// What `.delu/library/index.json` holds: this build's entries and the ones it keeps for others.
    fn disk_index(&self) -> DiskIndex {
        let mut disk = self.to_disk();
        for (k, a) in &self.foreign {
            disk.entry(k.clone()).or_insert_with(|| a.clone());
        }
        disk
    }

    fn to_disk(&self) -> DiskIndex {
        self.index
            .iter()
            .filter(|(_, m)| !m.local() && !m.rel.is_empty())
            .map(|(id, m)| {
                (
                    if m.folder.is_some() {
                        format!("{}/", m.rel)
                    } else {
                        m.rel.clone()
                    },
                    Attached::of(id, m),
                )
            })
            .collect()
    }

    /// This computer's state as the index has it; window sizes as on disk.
    fn local_state(&self) -> Local {
        let mut local = self.read_local();
        local.opened = self
            .index
            .iter()
            .filter(|(_, m)| m.opened > 0)
            .map(|(k, m)| (k.clone(), m.opened))
            .collect();
        // What is in an opened folder is read from disk, only the folder is kept.
        local.files = self
            .index
            .iter()
            .filter(|(_, m)| m.local() && m.parent.is_none())
            .map(|(k, m)| (k.clone(), m.clone()))
            .collect();
        local
    }

    fn save_local(&self, local: &Local) -> Result<()> {
        let path = self.local_file();
        let bytes = serde_json::to_vec_pretty(local)?;
        if crate::vfs::read(&path).is_ok_and(|b| b == bytes) {
            return Ok(());
        }
        if let Some(dir) = path.parent() {
            crate::vfs::create_dir_all(dir)?;
        }
        write_atomic(&path, &bytes)
    }

    fn recovery_dir(&self) -> PathBuf {
        recovery_dir_for(&self.key)
    }

    /// Serialize `doc` into the recovery copies, without taking the library
    /// write lock (atomic write only): safe at pause while a batch holds
    /// the lock. Returns the copy's path so the caller can discard it once
    /// a normal save has landed (the busy-pause landed flush); unconsumed
    /// copies are restored as separate “(recovered copy)” notes at open
    /// and never overwrite the original file.
    pub fn recover_later(&self, doc: &Document) -> Result<PathBuf> {
        self.write_recovery(&format!("{}.xml", uuid::Uuid::new_v4()), doc)
    }

    /// `recover_later` as one copy per note: the file is `<note_id>.xml`, so
    /// a second pause copy of the same note replaces the first instead of
    /// adding a second “(recovered copy)” at the next open. Written without
    /// the library lock, like `recover_later`.
    pub fn recover_later_for(&self, note_id: &str, doc: &Document) -> Result<PathBuf> {
        self.write_recovery(&format!("{note_id}.xml"), doc)
    }

    fn write_recovery(&self, file: &str, doc: &Document) -> Result<PathBuf> {
        let dir = self.recovery_dir();
        crate::vfs::create_dir_all(&dir)?;
        let path = dir.join(file);
        write_atomic(&path, docxml::serialize(doc).as_bytes())?;
        Ok(path)
    }

    fn path(&self, id: &str) -> PathBuf {
        match self.index.get(id) {
            Some(Meta { path: Some(p), .. }) => PathBuf::from(p),
            m if self.flat => self
                .top_dir
                .join("docs")
                .join(format!("{id}.{}", m.map_or("xml", ext_of))),
            Some(m) if !m.rel.is_empty() => self.abs(&m.rel),
            _ => self.internal().join("missing").join(id),
        }
    }

    /// The file a document is kept in.
    pub fn file_path(&self, id: &str) -> Option<PathBuf> {
        self.index
            .get(id)
            .filter(|m| m.folder.is_none())
            .map(|_| self.path(id))
    }

    /// A folder on disk: `None` the library itself. The old flat layout keeps
    /// folders only in its index, so they open as the library.
    pub fn folder_dir(&self, id: Option<&str>) -> Option<PathBuf> {
        match id {
            None => Some(self.top_dir.clone()),
            Some(id) => self
                .index
                .get(id)
                .filter(|m| m.folder.is_some())
                .map(|m| match &m.path {
                    Some(p) => PathBuf::from(p),
                    None if self.flat => self.top_dir.clone(),
                    None => self.abs(&m.rel),
                }),
        }
    }

    pub fn is_markdown(&self, id: &str) -> bool {
        self.index.get(id).is_some_and(|m| m.markdown)
    }
    pub fn kind(&self, id: &str) -> DocKind {
        self.index.get(id).map_or(DocKind::Doc, |m| m.kind)
    }
    fn named_by_file(&self, id: &str) -> bool {
        self.index.get(id).is_some_and(Meta::named_by_file)
    }

    /// The folder of a 本机文件, which its images are relative to.
    fn base(&self, id: &str) -> Option<PathBuf> {
        self.index
            .get(id)?
            .path
            .as_ref()
            .and_then(|p| std::path::Path::new(p).parent())
            .map(PathBuf::from)
    }

    /// The folder of the Markdown file at `file` and the vault its `![[…]]` embeds are looked
    /// up in.
    fn wiki_dirs(&self, file: &Path) -> Option<(PathBuf, PathBuf)> {
        Some((
            file.parent()?.to_path_buf(),
            crate::markdown::wiki_vault(file, Some(&self.top_dir), &[]),
        ))
    }

    /// The vault the `[[…]]` links of a Markdown file are looked up in, as the app follows them
    /// (`open_relative`): as a folder path from the library's top ("" is the whole library, which is
    /// where a link reaches across folders), and where it is on disk (its `.obsidian`, when it has
    /// one). Not `wiki_dirs`, whose vault is the first folder of the library, where an imported
    /// vault lands: a link from another folder could not follow its note there.
    fn link_vault(&self, id: &str) -> (String, PathBuf) {
        relink::vault_of(&self.path(id), &self.top_dir, |d| {
            d.join(".obsidian").fs_is_dir()
        })
    }

    /// The title of a Markdown file or a 画板: its file name.
    fn markdown_title(&self, id: &str) -> String {
        let Some(m) = self.index.get(id) else {
            return String::new();
        };
        match &m.path {
            Some(p) => std::path::Path::new(p)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
            None => m.name.clone().unwrap_or_default(),
        }
    }

    /// The folder a document is (or was, in the 回收站) in, which its links are relative to.
    fn doc_dir(&self, id: &str) -> String {
        let rel = self
            .index
            .get(id)
            .map(|m| m.rel.as_str())
            .or_else(|| self.trash.get(id).map(|t| t.meta.rel.as_str()))
            .unwrap_or("");
        parent_rel(rel).to_string()
    }

    /// Mentions as written in a file in folder `dir` (relative paths) as the ids of
    /// the documents they point at; mentions of nothing in the library stay
    /// as they are, and so do old `doc-id` ones. `job`, a move, says where what it
    /// has moved since was when the file was written, which may be in another top folder.
    fn links_to_ids(&self, dir: &Path, job: Option<&relink::Rewrite>, doc: &mut Document) {
        // None: the file was in another top folder, where a path means nothing in this index.
        let here = if dir == self.top_dir {
            Some(String::new())
        } else {
            crate::paths::portable_in(dir, &self.top_dir)
        };
        let mut by_rel: Option<HashMap<std::borrow::Cow<'_, str>, &str>> = None;
        layout::each_inline(doc, &mut |i| {
            let Some(l) = i.doc_link().cloned() else {
                return;
            };
            let Some(href) = docxml::doc_link_href(&i.xml) else {
                return;
            };
            let by_rel = by_rel.get_or_insert_with(|| {
                self.index
                    .iter()
                    .filter(|(_, m)| !m.local() && m.folder.is_none())
                    .filter_map(|(k, m)| {
                        let rel = match job.and_then(|j| j.was_at.get(k)) {
                            Some(was) => crate::paths::portable_in(was, &self.top_dir)?.into(),
                            None => std::borrow::Cow::Borrowed(m.rel.as_str()),
                        };
                        Some((rel, k.as_str()))
                    })
                    .collect()
            });
            let found = here
                .as_deref()
                .and_then(|d| layout::resolve(d, &href))
                .and_then(|rel| by_rel.get(rel.as_str()).map(|k| (*k).to_string()))
                .or_else(|| {
                    // (`resolve` over the top: what it refuses is no path here either)
                    layout::resolve("", href.trim_start_matches("../"))?;
                    let path = href.split(['#', '?']).next().unwrap_or("");
                    job?.mentionable
                        .get(&crate::paths::resolve(path, dir))
                        .cloned()
                });
            if let Some(id) = found {
                *i = docxml::to_inline(crate::model::InlineKind::DocLink(
                    crate::model::InlineDocLink { id, title: l.title },
                ));
            }
        });
    }

    /// The other way: mentions of documents in the library (or in the 回收站,
    /// by where they were) as paths relative to `dir`.
    fn links_to_paths(&self, dir: &str, doc: &mut Document) {
        layout::each_inline(doc, &mut |i| {
            let Some(l) = i.doc_link().cloned() else {
                return;
            };
            if docxml::doc_link_href(&i.xml).is_some() {
                return;
            }
            let target = self
                .index
                .get(&l.id)
                .or_else(|| self.trash.get(&l.id).map(|t| &t.meta))
                .filter(|m| !m.local() && m.folder.is_none() && !m.rel.is_empty());
            if let Some(m) = target {
                i.xml = docxml::doc_link_href_xml(&layout::relative(dir, &m.rel), &l.title);
            }
        });
    }

    /// What `relocate` looks at to tell whether `id`'s file needs rewriting: its links to
    /// files, and its pictures and attachments in the library as links from its folder. A
    /// Markdown file names those from itself. A DocxXML page names them from the library's
    /// top, so its own move changes none and `.assets` (which never moves) is left out; the
    /// others are written here as from its folder up to the top and down again
    /// (`../P/图.png` in `P`), which no longer reads the same once a folder in that path moves.
    fn file_refs(&self, id: &str, doc: &Document) -> Vec<String> {
        let mut out = file_links(doc);
        let (dir, markdown) = (self.doc_dir(id), self.is_markdown(id));
        if markdown {
            out.extend(
                doc.inline_pictures()
                    .into_iter()
                    .filter(|h| layout::file_link(h)),
            );
            // A reference definition is read as words; a move rewrites its address too.
            doc.for_each_block(|b| {
                if b.text.text.contains("]:") {
                    out.extend(
                        delu_md::addresses(&b.text.text)
                            .into_iter()
                            .map(|a| a.url)
                            .filter(|h| layout::file_link(h)),
                    );
                }
            });
        }
        for src in doc.asset_sources() {
            let Some(rel) = crate::paths::portable_in(Path::new(&src), &self.top_dir) else {
                continue;
            };
            if markdown {
                out.push(as_href(&layout::relative(&dir, &rel)));
            } else if !rel.starts_with(".assets/") {
                out.push(as_href(&format!(
                    "{}{rel}",
                    "../".repeat(dir.split('/').filter(|s| !s.is_empty()).count())
                )));
            }
        }
        out.sort();
        out.dedup();
        out
    }

    /// What `list` would take of `id`'s file as its links (`Parsed::files`, `Parsed::front`), read now.
    fn read_wiki_links(&self, id: &str) -> Option<(Vec<String>, Vec<String>)> {
        let text = crate::vfs::read_to_string(self.path(id)).ok()?;
        let doc = self.parse_doc(id, &text).ok()?;
        Some((self.file_refs(id, &doc), self.front_links(id, &text)))
    }

    /// The pages the `[[…]]` links in the front matter of `text` (the file of `id`) name, each once.
    fn front_links(&self, id: &str, text: &str) -> Vec<String> {
        if self.is_markdown(id) {
            relink::front_names(text)
        } else {
            vec![]
        }
    }

    /// The file of `id` where the move `job` found it (where it is, with none).
    fn path_before(&self, id: &str, job: Option<&relink::Rewrite>) -> PathBuf {
        match job.and_then(|j| j.was_at.get(id)) {
            Some(path) => path.clone(),
            None => self.path(id),
        }
    }

    /// Where what the move `job` found at `path` is now.
    fn path_after(&self, path: &Path, job: Option<&relink::Rewrite>) -> PathBuf {
        job.and_then(|j| j.moved(path))
            .unwrap_or_else(|| path.to_path_buf())
    }

    /// `text` (a file's contents) as a document.
    fn parse_doc(&self, id: &str, text: &str) -> Result<Document> {
        self.parse_doc_before(id, text, None)
    }

    /// `parse_doc`; with a move's `job`, as the page read before it: its links, mentions and
    /// pictures from the folder it was in, each file that has moved since looked for where it went.
    fn parse_doc_before(
        &self,
        id: &str,
        text: &str,
        job: Option<&relink::Rewrite>,
    ) -> Result<Document> {
        if !self.is_markdown(id) {
            let mut doc = docxml::parse(text)?;
            if text.contains("href=") {
                let path = self.path_before(id, job);
                self.links_to_ids(path.parent().unwrap_or(&self.top_dir), job, &mut doc);
            }
            self.sources_here(id, &mut doc, false, job);
            return Ok(doc);
        }
        let doc =
            crate::markdown::parse_file(text, &self.markdown_title(id), self.base(id).as_deref());
        Ok(self.markdown_after_parse(id, text, doc, job))
    }

    /// What a parsed Markdown page takes from the library: the rest of `parse_doc`, also run on
    /// a page parsed off the main thread (`MarkdownLoad`).
    fn markdown_after_parse(
        &self,
        id: &str,
        text: &str,
        mut doc: Document,
        job: Option<&relink::Rewrite>,
    ) -> Document {
        // Column widths set here, which the file cannot hold.
        if let Some(w) = self
            .index
            .get(id)
            .map(|m| &m.table_widths)
            .filter(|w| !w.is_empty())
        {
            crate::markdown::apply_table_widths(&mut doc.blocks, w);
        }
        // A library file's `![](pics/a.png)` is beside it, as anywhere else.
        if self.base(id).is_none()
            && let Some(dir) = self.path_before(id, job).parent()
        {
            crate::markdown::resolve_present_by(&mut doc.blocks, dir, &|p| {
                let p = self.path_after(p, job);
                p.fs_is_file() || crate::vfs::lazy(&p)
            });
        }
        // Obsidian's `![[picture.png]]` shows as the picture; the file keeps saying `![[…]]`.
        if text.contains("![[") {
            let file = self.path_before(id, job);
            let library = Self::came_from(id, job).unwrap_or(&self.top_dir);
            if let Some(dir) = file.parent() {
                let vault = crate::markdown::wiki_vault(&file, Some(library), &[]);
                crate::markdown::wiki_images(&mut doc.blocks, dir, Some(&vault));
            }
        }
        // Images a Markdown file carries inline (#133) become assets, so the
        // page shows them and an export writes them like any other picture.
        crate::data_images::absorb(&mut doc.blocks, &self.top_dir);
        // What is not beside it is the library's (`.assets/…`, as older builds wrote
        // it), or another system's absolute path to one of its files.
        if self.base(id).is_none() {
            self.sources_here(id, &mut doc, true, job);
        }
        doc
    }

    /// A Markdown page of `OFF_THREAD_BYTES` or more, to read and parse off the main thread
    /// (`MarkdownLoad::run`) and finish with `finish_markdown_load`. None for anything else, which
    /// `load_for_edit` reads as before, its errors included.
    pub fn markdown_load(&self, id: &str) -> Option<MarkdownLoad> {
        if !self.index.contains_key(id) || !self.is_markdown(id) {
            return None;
        }
        let path = self.path(id);
        if crate::vfs::is_dataless(&path)
            || crate::vfs::metadata(&path).ok()?.len() < OFF_THREAD_BYTES
        {
            return None;
        }
        Some(MarkdownLoad {
            title: self.markdown_title(id),
            base: self.base(id),
            path,
        })
    }

    /// `load_for_edit` for a page `MarkdownLoad::run` read and parsed: what it takes from the
    /// library, and the baseline it was read at. An error when the page has gone or moved since.
    pub fn finish_markdown_load(
        &self,
        id: &str,
        read: ReadMarkdown,
        shared: bool,
    ) -> Result<Document> {
        anyhow::ensure!(
            self.index.contains_key(id) && self.path(id) == read.path,
            "The note was moved or deleted while it was being read"
        );
        let doc = self.markdown_after_parse(id, &read.text, read.doc, None);
        if !shared {
            self.hold(id, read.text);
            self.written.borrow_mut().remove(id);
        }
        Ok(doc)
    }

    /// The pages that link to `page`, the file of the page named `stem`: by name (`[[stem]]`,
    /// `[[stem|alias]]` and the embed `![[stem]]`, as Obsidian names a page by its file stem) or
    /// by an address that leads to it (`link_leads_to`), which is how a `[[…]]` is written once
    /// the two are in different top-level folders. Read from what the last listing parsed
    /// (`Parsed::files`), so no file is read: the sidebar's "Linked here" at 5,000 notes used to
    /// read every page on each open (75-100 ms).
    ///
    /// A heading link (`[[stem#Heading]]`) never matched this rule, and a link inside a code span
    /// (` `[[stem]]` `) is not a link, so neither is here. Pages not listed yet (still loading) and
    /// edits no listing has seen are not counted, as for [`Entry::links`](crate::store::Entry).
    pub fn linking_pages(&self, stem: &str, page: &Path) -> Vec<&str> {
        let names = |id: &str, files: &[String], front: &[String]| {
            let from = self.path(id);
            files
                .iter()
                .any(|link| link_leads_to(link, &from, stem, page))
                || front
                    .iter()
                    .any(|name| crate::markdown::wiki_names_page(name, stem))
        };
        self.parsed
            .ids()
            .filter(|id| match self.parsed_as_on_disk(id) {
                Some(p) => names(id, &p.files, &p.front),
                // The file is not the one the listing parsed (written by a copy of the library, a sync
                // or another program since): it says what it says now.
                None => self
                    .read_wiki_links(id)
                    .is_some_and(|(files, front)| names(id, &files, &front)),
            })
            .map(String::as_str)
            .collect()
    }

    /// Each listed note's file with what its links name, as the last listing or save read them:
    /// no file is read or looked at.
    pub fn note_links(&self) -> impl Iterator<Item = (PathBuf, Vec<Named>)> + '_ {
        self.parsed.all_names().filter_map(|(id, files, front)| {
            if files.is_empty() && front.is_empty() {
                return None;
            }
            let from = self.path(id);
            let page = |raw: &str| {
                let raw = raw.strip_prefix('!').unwrap_or(raw);
                Named::Page(raw.split(['|', '#']).next().unwrap_or(raw).to_owned())
            };
            let named = files
                .iter()
                .filter_map(|link| match link.strip_prefix("delu-wiki:") {
                    Some(raw) => Some(page(raw)),
                    None => layout::link_target(from.parent()?, link).map(Named::File),
                });
            let named = named.chain(front.iter().map(|raw| page(raw))).collect();
            Some((from, named))
        })
    }

    /// Changes whenever what `note_links` returns may have: a reader that keeps the answer asks
    /// this first.
    #[must_use]
    pub fn links_stamp(&self) -> u64 {
        self.parsed.stamp
    }

    /// The top folder page `id` was in when `job`'s move began, when that was another one.
    fn came_from<'a>(id: &str, job: Option<&'a relink::Rewrite>) -> Option<&'a Path> {
        job.filter(|j| j.was_at.contains_key(id))?
            .copy_from
            .as_deref()
    }

    /// The libraries page `id` names its pictures from, innermost first: this one's top and every
    /// folder above the page holding a library of its own (`.delu/library/`). One top-level folder nested
    /// in another shares its pages with it; a page there reads and writes `.assets/x.png` the
    /// same way through either (the innermost library that has the file). Just this one's top
    /// when nothing nests.
    fn library_tops(&self, id: &str, job: Option<&relink::Rewrite>) -> Vec<PathBuf> {
        let mut out = vec![];
        if !self.flat && self.index.get(id).is_some_and(|m| !m.local()) {
            let mut dir = self.path_before(id, job).parent().map(Path::to_path_buf);
            while let Some(d) = dir {
                let format = d.join(INTERNAL).join("format.json");
                if d == self.top_dir || self.path_after(&format, job).fs_is_file() {
                    out.push(d.clone());
                }
                dir = d.parent().map(Path::to_path_buf);
            }
        }
        if !out.contains(&self.top_dir) {
            // A page that came from another top folder reads its pictures from there first.
            if Self::came_from(id, job).is_some() {
                out.push(self.top_dir.clone());
            } else {
                out.insert(0, self.top_dir.clone());
            }
        }
        out
    }

    /// A page's sources as this computer reads them (docs/architecture/FORMAT.md): a relative one
    /// from its library (`library_tops`: the innermost that has the file); an absolute one
    /// that is not here (another system's, or the library has moved) as the same file in
    /// the library's images folder, when it is there, so the next save writes it relative.
    /// Links, data and files outside the library stay as written. `assets_only`: only
    /// those that are in a library's images folder here.
    fn sources_here(
        &self,
        id: &str,
        doc: &mut Document,
        assets_only: bool,
        job: Option<&relink::Rewrite>,
    ) {
        // Looked up for the first source that needs it: walking up for the libraries took a
        // `stat` per folder level for every page listed, most of which have no sources.
        let tops = std::cell::OnceCell::new();
        let tops = || tops.get_or_init(|| self.library_tops(id, job));
        let assets = std::cell::OnceCell::new();
        let assets = || {
            assets.get_or_init(|| {
                tops()
                    .iter()
                    .map(|t| Self::assets_in(t))
                    .collect::<Vec<PathBuf>>()
            })
        };
        let here = |src: &str| -> Option<PathBuf> {
            if src.is_empty() || src.contains("://") || src.starts_with("data:") {
                return None;
            }
            if !crate::paths::is_absolute_anywhere(src) {
                // As `image_path_in` has read them: a folder in it, no scheme.
                if !(src.contains(['/', '\\']) && !src.contains(':')) {
                    return None;
                }
                let at: Vec<PathBuf> = tops()
                    .iter()
                    .map(|t| crate::paths::resolve(src, t))
                    .collect();
                return at
                    .iter()
                    .find(|p| self.path_after(p, job).fs_exists())
                    .or(at.first())
                    .cloned();
            }
            if Path::new(src).fs_is_absolute() && self.path_after(Path::new(src), job).fs_exists() {
                return None;
            }
            tops().iter().find_map(|t| in_assets(t, src))
        };
        doc.map_sources(|src| {
            here(src)
                .filter(|p| !assets_only || assets().iter().any(|a| p.starts_with(a)))
                .map(|p| p.to_string_lossy().into_owned())
        });
    }

    /// `doc` with its library's own files written relative to it with `/`
    /// (`.assets/x.png`; docs/architecture/FORMAT.md; the innermost of `library_tops` that holds
    /// the file), None when it has none to change. Files outside keep their absolute
    /// path. (A Markdown page writes its own relative to its file: `markdown::Options::dir`.)
    fn portable_sources(&self, id: &str, doc: &Document) -> Option<Document> {
        let tops = self.library_tops(id, None);
        let portable = |src: &str| {
            Path::new(src)
                .fs_is_absolute()
                .then(|| {
                    tops.iter()
                        .find_map(|t| crate::paths::portable_in(Path::new(src), t))
                })
                .flatten()
        };
        let cover = doc.cover.as_ref().map(|c| c.src.as_str());
        if !doc
            .asset_sources()
            .iter()
            .map(String::as_str)
            .chain(cover)
            .any(|s| portable(s).is_some())
        {
            return None;
        }
        let mut out = doc.clone();
        out.map_sources(portable);
        Some(out)
    }

    /// `doc` as `id`'s file contents; a Markdown file keeps the front matter it has on disk.
    fn serialize_doc(&self, id: &str, doc: &Document, disk: Option<&str>) -> String {
        self.serialize_with_copies(id, doc, disk).0
    }

    /// `serialize_doc`, and the refusal a preserving save would hit (audit
    /// H3/later): link-rewriting writers must leave the file alone and say
    /// so rather than write the candidate text over it.
    fn serialize_doc_checked(
        &self,
        id: &str,
        doc: &Document,
        disk: Option<&str>,
    ) -> (String, Option<String>) {
        let (text, _copies, refusal) = self.serialize_with_copies(id, doc, disk);
        (text, refusal)
    }

    /// `serialize_doc`, and the library files a 本机文件 needs copied beside
    /// it: (source, path relative to its folder). The third element refuses
    /// the save (audit F2): writing would rewrite blocks nobody touched.
    fn serialize_with_copies(
        &self,
        id: &str,
        doc: &Document,
        disk: Option<&str>,
    ) -> (String, Vec<(PathBuf, String)>, Option<String>) {
        self.serialize_as(id, doc, disk, self.is_markdown(id))
    }

    /// `serialize_with_copies` in a chosen format: M5 needs it for a note
    /// no longer in the index, whose format the index no longer records
    /// but the editor's loaded baseline still carries.
    fn serialize_as(
        &self,
        id: &str,
        doc: &Document,
        disk: Option<&str>,
        markdown: bool,
    ) -> (String, Vec<(PathBuf, String)>, Option<String>) {
        if !markdown {
            let portable = self.portable_sources(id, doc);
            let doc = portable.as_ref().unwrap_or(doc);
            if !self.flat && !doc.doc_links().is_empty() {
                let mut doc = doc.clone();
                self.links_to_paths(&self.doc_dir(id), &mut doc);
                return (docxml::serialize(&doc), vec![], None);
            }
            return (docxml::serialize(doc), vec![], None);
        }
        self.serialize_md(id, doc, disk, disk, &Leaves::Same)
    }

    /// `serialize_as` for Markdown: `layout` the text whose envelope (BOM, front matter) is kept,
    /// `original` the text whose untouched blocks stay as written (None: written fresh), `to`
    /// where the note's pictures and files are written for.
    fn serialize_md(
        &self,
        id: &str,
        doc: &Document,
        layout: Option<&str>,
        original: Option<&str>,
        to: &Leaves<'_>,
    ) -> (String, Vec<(PathBuf, String)>, Option<String>) {
        let layout = delu_md::locate(layout.unwrap_or(""));
        let front = crate::markdown::front_matter_without_bom(&layout);
        let typed = doc
            .front
            .as_ref()
            .and_then(|f| typed_front(front, f, layout.body().contains("\r\n")));
        let front = typed.as_deref().unwrap_or(front);
        // The title is the file's name, shortened and cleaned up to be one (120 bytes, no `:`):
        // what the name cannot hold stays in the front matter, so a reload loses none of it.
        let front = match self.index.get(id) {
            _ if !matches!(to, Leaves::Same) => std::borrow::Cow::Borrowed(front),
            Some(m) if !self.flat && !m.attachment() => crate::markdown::front_with_title(
                front,
                &doc.title.text,
                &self.markdown_title(id),
                m.local(),
                self.titled.borrow().get(id).map(String::as_str),
                &layout,
            ),
            _ => std::borrow::Cow::Borrowed(front),
        };
        let front = front.as_ref();
        let base = match to {
            Leaves::Same => self.base(id),
            Leaves::Beside { dir, .. } => Some(dir.to_path_buf()),
        };
        let name = match to {
            Leaves::Same => base.is_some().then(|| self.markdown_title(id)),
            Leaves::Beside { stem, .. } => Some((*stem).to_string()),
        };
        let copied = self.copied.borrow();
        let opened = self.opened.borrow();
        let wiki = original
            .filter(|d| d.contains("![["))
            .and_then(|_| self.wiki_dirs(&self.path(id)));
        // A library file's pictures are written relative to its folder too, never as absolute paths.
        let file = self.path(id);
        let dir = file
            .parent()
            .filter(|_| base.is_none() && matches!(to, Leaves::Same));
        // Mentions as links relative to the file (a folder's with a closing `/`), as a DocxXML page writes them (#471).
        let from = self.doc_dir(id);
        let mention = |to: &str| self.mention_address(&from, to);
        let mentions: Option<&dyn Fn(&str) -> Option<String>> =
            (base.is_none() && !self.flat && matches!(to, Leaves::Same)).then_some(&mention);
        // A file in an Obsidian vault (in this library) puts new attachments where the vault does (#513).
        let attach = dir
            .and_then(|d| {
                d.ancestors()
                    .find(|v| v.starts_with(&self.top_dir) && v.join(".obsidian").fs_is_dir())
            })
            .map(crate::markdown::Attach::of);
        let out = crate::markdown::write_file_with_layout(
            doc,
            front,
            &crate::markdown::Options {
                library_dir: Some(&self.top_dir),
                base: base.as_deref(),
                name: name.as_deref(),
                copied: copied.get(id).filter(|_| matches!(to, Leaves::Same)),
                original,
                opened: opened
                    .get(id)
                    .filter(|_| matches!(to, Leaves::Same))
                    .map(String::as_str),
                wiki: wiki.as_ref().map(|(d, v)| (d.as_path(), Some(v.as_path()))),
                dir,
                mentions,
                attach: attach.as_ref(),
                ..Default::default()
            },
            &layout,
        );
        (
            format!("{}{}", layout.bom(), out.text),
            out.files,
            out.refusal,
        )
    }

    /// The link to mentioned document or folder `to` from the library folder `from`.
    fn mention_address(&self, from: &str, to: &str) -> Option<String> {
        self.index
            .get(to)
            .filter(|m| !m.local() && !m.rel.is_empty())
            .map(|m| {
                format!(
                    "{}{}",
                    layout::relative(from, &m.rel),
                    if m.folder.is_some() { "/" } else { "" }
                )
            })
    }

    /// The address note `id`'s file writes for a file card or a mention it holds (None: it
    /// writes the words alone). What [`crate::editor::core::Core::address_of`] asks.
    pub fn object_address(&self, id: &str, object: &crate::model::InlineKind) -> Option<String> {
        use crate::model::InlineKind;
        let base = self.base(id);
        match object {
            InlineKind::File(f) => {
                let file = self.path(id);
                crate::markdown::file_address(
                    f,
                    &crate::markdown::Options {
                        in_place: true,
                        library_dir: Some(&self.top_dir),
                        base: base.as_deref(),
                        dir: file.parent().filter(|_| base.is_none()),
                        ..Default::default()
                    },
                )
            }
            InlineKind::DocLink(l) if base.is_none() && !self.flat => {
                self.mention_address(&self.doc_dir(id), &l.id)
            }
            _ => None,
        }
    }

    /// The text of Markdown note `id` as its file holds it; None for a DocxXML page.
    pub fn markdown_text(&self, id: &str) -> Option<String> {
        self.is_markdown(id).then(|| self.read_doc_text(id).ok())?
    }

    /// Markdown note `id` leaving the library as text: its own file `disk`, byte for byte, but
    /// for the pictures and files `to` moves (their addresses change, as in an import), what does
    /// not go with it (`leaving`) and Delupad's own `delu-id:` line, which belongs to the
    /// library. `doc` is the note as edited when it is not what `disk` says (None: the note as it
    /// is on disk).
    pub fn export_markdown(
        &self,
        id: &str,
        disk: &str,
        doc: Option<&Document>,
        to: Leaves<'_>,
    ) -> Result<crate::markdown::Export> {
        let parsed;
        let (text, files) = if doc.is_none() && matches!(to, Leaves::Same) {
            (disk.to_string(), vec![])
        } else {
            let doc = match doc {
                Some(d) => d,
                None => {
                    parsed = self.parse_doc(id, disk)?;
                    &parsed
                }
            };
            let (text, files, refusal) = self.serialize_md(id, doc, Some(disk), Some(disk), &to);
            if refusal.is_some() {
                // No form that keeps the file's lines reads back as this document (a picture's new
                // address changed what a neighbour means): written fresh, as an import does.
                let (text, files, _) = self.serialize_md(id, doc, Some(disk), None, &to);
                (text, files)
            } else {
                (text, files)
            }
        };
        let text = delu_md::frontmatter_remove(&text, "delu-id");
        let left = crate::leaving::leaving(&text, &|p| match to {
            Leaves::Same => false,
            // Copied there with the text, or already there (exported into the library itself).
            Leaves::Beside { dir, stem } => {
                p.starts_with(&format!("{stem}.assets/")) || dir.join(p).fs_is_file()
            }
        });
        Ok(crate::markdown::Export {
            text: left.text,
            files,
            missing: 0,
            refusal: None,
            pictures: left.pictures,
        })
    }

    /// Take the library's write lock and adopt what other copies wrote since
    /// this one last looked. Every change is written through, so memory holds
    /// nothing the disk does not. A lock failure must never allow an unguarded write.
    fn begin_write(&mut self) -> Result<WriteLock> {
        self.writes.set(self.writes.get() + 1);
        // Inside a batch the lock is held and memory is what the disk will be.
        if self.batch.lock.is_some() {
            return Ok(WriteLock(vec![]));
        }
        crate::vfs::create_dir_all(self.internal())?;
        let lock = WriteLock(self.lock_files(self.v5)?);
        // Another copy moved it to the new layout meanwhile: nothing more is written here.
        anyhow::ensure!(
            !self.flat || !self.top_dir.join(INTERNAL).join("format.json").fs_exists(),
            "The library was upgraded to a new format; please reopen Delupad"
        );
        let marker: FormatMarker =
            serde_json::from_slice(&crate::vfs::read(self.internal().join("format.json"))?)?;
        anyhow::ensure!(
            marker.format <= FORMAT,
            "This library was created by a newer version of Delupad; please upgrade before opening it"
        );
        anyhow::ensure!(
            (self.v5 || marker.format < 5) && (self.v6 || marker.format < 6),
            "The library was upgraded to a new format; please reopen Delupad"
        );
        // An unreadable index is not judged here (that is `open`'s job): the
        // version in memory is written back unchanged.
        // Memory as the disk is already (`Synced`): nothing to take in.
        let read = self.v5 && !self.meta_held();
        let mut unsaved = false;
        if self.v5 {
            if read {
                let before = std::mem::take(&mut self.index);
                self.load_meta(&mut vec![]);
                unsaved = self.reclaim_open(before);
            }
        } else if self.flat {
            if let Some(index) = reread::<HashMap<String, Meta>>(&self.index_file()) {
                self.index = index;
                self.index.retain(|id, _| safe_entry_id(id));
                self.index.values_mut().for_each(Meta::take_star);
            }
        } else if let Some(disk) = reread::<DiskIndex>(&self.index_file()) {
            let before = std::mem::take(&mut self.index);
            let local = self.read_local();
            self.index = self.from_disk(&disk, &local);
            self.foreign = foreign_of(&disk);
            self.reclaim_open(before);
        }
        if !self.v6
            && let Some(trash) = reread(&self.trash_index_file())
        {
            self.trash = checked_trash(trash);
        }
        self.apply_pending_opened();
        if unsaved {
            *self.synced.get_mut() = None;
        } else if read {
            self.mark_synced(true, HashSet::new());
        }
        Ok(lock)
    }

    /// An index just re-read from disk gets the 最近打开 times not written yet.
    fn apply_pending_opened(&mut self) {
        for (id, t) in &self.view.get_mut().opened {
            if let Some(m) = self.index.get_mut(id) {
                m.opened = m.opened.max(*t);
            }
        }
    }

    /// Write what [`Self::touch`] and [`Self::remember_scroll`] kept in memory.
    /// The window calls this once switching stops and on quit; dropping the store does too.
    pub fn flush_view_state(&mut self) -> Result<()> {
        self.save_inodes();
        let scroll = std::mem::take(&mut self.view.get_mut().scroll);
        // The times stay pending until written: `begin_write` puts them back on the re-read index.
        let opened = if self.view.get_mut().opened.is_empty() {
            Ok(())
        } else {
            self.begin_write()
                .and_then(|_lock| {
                    if self.flat {
                        self.save_index()
                    } else {
                        self.save_local(&self.local_state())
                            .map(|()| self.local_written())
                    }
                })
                .map(|()| self.view.get_mut().opened.clear())
        };
        if scroll.is_empty() {
            return opened;
        }
        let mut s = self.settings();
        let mut changed = false;
        for (id, top) in scroll {
            changed |= match top {
                Some((ix, y)) => s.scroll_top.insert(id, [ix as f32, y]) != Some([ix as f32, y]),
                None => s.scroll_top.remove(&id).is_some(),
            };
        }
        opened.and(if changed {
            self.save_settings(&s)
        } else {
            Ok(())
        })
    }

    /// An editor still open on a document whose entry another copy of the app
    /// dropped (an older build that does not know its kind) keeps its id while
    /// its file is where it was: the index re-read gave the file a new id, or none.
    ///
    /// True when it put one back: memory then has more than the disk, until a save writes it.
    fn reclaim_open(&mut self, before: HashMap<String, Meta>) -> bool {
        let open: Vec<String> = self
            .loaded
            .borrow()
            .keys()
            .filter(|id| !self.index.contains_key(*id))
            .cloned()
            .collect();
        let mut changed = false;
        for id in open {
            let Some(old) = before
                .get(&id)
                .filter(|m| !m.local() && m.folder.is_none() && !m.rel.is_empty())
            else {
                continue;
            };
            let other = self
                .index
                .iter()
                .find(|(_, m)| !m.local() && m.folder.is_none() && m.rel == old.rel)
                .map(|(k, _)| k.clone());
            match other {
                Some(other) => {
                    self.index.remove(&other);
                }
                None if self.abs(&old.rel).fs_exists() => {}
                None => continue,
            }
            self.index.insert(id, old.clone());
            changed = true;
        }
        if changed {
            derive_tree(&mut self.index);
        }
        changed
    }

    fn save_index(&self) -> Result<()> {
        if self.batch.lock.is_some() {
            self.batch.index.set(true);
            return Ok(());
        }
        // The old layout keeps everything in its index, as older builds expect.
        if self.flat {
            return save_json(&self.index_file(), &self.index);
        }
        if self.v5 {
            return self.save_meta();
        }
        save_json(&self.index_file(), &self.disk_index())?;
        self.save_local(&self.local_state())
    }

    /// Run `f` as one write: the library is locked once and the index written
    /// once at the end, so importing or deleting a hundred documents costs
    /// about what one does. Files are written as `f` goes and the index
    /// last, so a failure or crash midway never leaves an entry without its
    /// file: the files already written are picked up by the next `list`
    /// (the old layout's `docs/` too), as files added in the Finder are.
    /// Batches nest; the outermost one writes.
    pub fn batch<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> Result<T> {
        self.begin_batch()?;
        let out = f(self);
        self.end_batch()?;
        Ok(out)
    }

    /// `batch` for callers that cannot hand over a closure (the window's
    /// store is shared): every `begin_batch` that succeeded needs its `end_batch`.
    pub fn begin_batch(&mut self) -> Result<()> {
        if self.batch.depth == 0 {
            let lock = self.begin_write()?;
            self.batch.lock = Some(lock);
        }
        self.batch.depth += 1;
        Ok(())
    }

    pub fn end_batch(&mut self) -> Result<()> {
        anyhow::ensure!(self.batch.depth > 0, "No batch write is in progress");
        self.batch.depth -= 1;
        if self.batch.depth > 0 {
            return Ok(());
        }
        let lock = self.batch.lock.take();
        // The documents' folders reach the disk before the index naming them.
        let mut r: Result<()> = Ok(());
        #[cfg(unix)]
        for dir in self.batch.dirs.take() {
            if let Err(e) = crate::vfs::File::open(&dir).and_then(|f| sync_file(&f, Flush::Full)) {
                r = Err(e.into());
            }
        }
        #[cfg(not(unix))]
        self.batch.dirs.take();
        if self.batch.index.take() && r.is_ok() {
            r = self.save_index();
        }
        drop(lock);
        r
    }

    /// Write a document's file; in a batch its folder is synced at the end.
    fn write_file(&self, path: &Path, bytes: &[u8]) -> Result<()> {
        if self.batch.lock.is_none() {
            write_atomic(path, bytes)?;
            self.record_written(path);
            return Ok(());
        }
        self.write_file_expected(path, bytes, None)
    }

    /// `write_file` for a note being saved over the bytes at `expected`
    /// (the snapshot its serialization started from; `None` expects no file
    /// there): a change from outside that landed while serializing is
    /// refused at the rename instead of overwritten (audit H2). In batch
    /// mode the write is queued and lands later whole; the editor's save
    /// path is never batched.
    fn write_file_expected(
        &self,
        path: &Path,
        bytes: &[u8],
        expected: Option<&[u8]>,
    ) -> Result<()> {
        if self.batch.lock.is_none() {
            write_atomic_checked(path, bytes, expected)?;
            self.record_written(path);
            return Ok(());
        }
        write_atomic_then(path, bytes, false)?;
        self.record_written(path);
        if let Some(dir) = path.parent() {
            let mut dirs = self.batch.dirs.borrow_mut();
            if !dirs.iter().any(|d| d == dir) {
                dirs.push(dir.to_path_buf());
            }
        }
        Ok(())
    }

    /// A name for a new entry in folder `dir`: `base` (plus `.ext` for a
    /// document), numbered when taken, by a file or by another entry. `own`
    /// is the entry being renamed, whose current name does not count.
    fn free_name(&self, dir: &str, base: &str, ext: Option<&str>, own: Option<&str>) -> String {
        let own_rel = own
            .and_then(|id| self.index.get(id))
            .map(|m| m.rel.as_str());
        // Other entries, case-folded: two names that differ only in case are one name on macOS and
        // Windows. The entry being renamed is left out (its own name in another case is free), but
        // only it: on a case-sensitive disk another entry may hold that case variant (C04-10).
        let taken: HashSet<String> = self
            .index
            .iter()
            .filter(|(k, m)| own != Some(k.as_str()) && !m.local() && parent_rel(&m.rel) == dir)
            .map(|(_, m)| m.rel.to_lowercase())
            .collect();
        for n in 1..=u32::MAX {
            let stem = if n == 1 {
                base.to_string()
            } else {
                layout::numbered(base, n)
            };
            let name = match ext {
                Some(e) => format!("{stem}.{e}"),
                None => stem,
            };
            let rel = join_rel(dir, &name);
            let low = rel.to_lowercase();
            if own_rel == Some(rel.as_str()) {
                return name;
            }
            let path = self.abs(&rel);
            // A file at the name counts unless it is the entry itself, seen in another case.
            let on_disk = (path.fs_symlink_metadata().is_ok()
                && !own_rel.is_some_and(|o| same_file_at(&self.abs(o), &path)))
                || layout::placeholder(&path).is_some_and(|p| p.fs_exists());
            if !taken.contains(&low) && !on_disk {
                return name;
            }
        }
        // Four billion names taken: one no other can have.
        let stem = format!("{base} {}", uuid::Uuid::new_v4());
        match ext {
            Some(e) => format!("{stem}.{e}"),
            None => stem,
        }
    }

    /// The old layout's marker raised to 3 before its first Markdown document
    /// or 本机文件: older builds would drop their `markdown` / `path` / `name`.
    fn require_markdown_format(&self) -> Result<()> {
        let path = self.internal().join("format.json");
        let format = reread::<FormatMarker>(&path).map_or(0, |m| m.format);
        if format < 3 {
            write_atomic(
                &path,
                &serde_json::to_vec_pretty(&FormatMarker {
                    format: 3,
                    id: String::new(),
                })?,
            )?;
        }
        Ok(())
    }

    /// The old layout as opened: pages that had pages under them (FORMAT 1)
    /// become folders, as older builds did.
    fn flat_folders(&mut self) -> Result<()> {
        let format =
            reread::<FormatMarker>(&self.internal().join("format.json")).map_or(0, |m| m.format);
        if format >= 2 {
            return Ok(());
        }
        let _lock = self.begin_write()?;
        let backup = self.top_dir.join("index.before-folders.json");
        if !backup.fs_exists() {
            write_atomic(&backup, &serde_json::to_vec_pretty(&self.index)?)?;
        }
        let docs = self.top_dir.join("docs");
        let mut index = self.index.clone();
        migrate::pages_to_folders(
            &mut index,
            |id| docs.join(format!("{id}.xml")).fs_is_file(),
            |id| {
                crate::vfs::read_to_string(docs.join(format!("{id}.xml")))
                    .ok()
                    .and_then(|x| docxml::parse(&x).ok())
                    .map(|d| d.title.text)
            },
        );
        self.index = index;
        self.save_index()?;
        write_atomic(
            &self.internal().join("format.json"),
            &serde_json::to_vec_pretty(&FormatMarker {
                format: 2,
                id: String::new(),
            })?,
        )
    }

    /// `list` in the old layout: the files in `docs/` (a `.md` dropped there by
    /// hand too) and the folders of the index.
    fn list_flat(&mut self, locked: bool) -> Vec<Entry> {
        let mut out = vec![];
        let mut dirty = false;
        let files: Vec<(String, PathBuf, bool)> = crate::vfs::read_dir(self.top_dir.join("docs"))
            .map(|rd| {
                rd.flatten()
                    .map(|e| e.path())
                    .filter_map(|p| {
                        let markdown = match p.extension().and_then(|s| s.to_str()) {
                            Some("xml") => false,
                            Some("md") => true,
                            _ => return None,
                        };
                        Some((p.file_stem()?.to_str()?.to_string(), p, markdown))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let local: Vec<(String, PathBuf, bool)> = self
            .index
            .iter()
            .filter_map(|(id, m)| Some((id.clone(), PathBuf::from(m.path.as_ref()?), true)))
            .collect();
        for (id, p, markdown) in files.into_iter().chain(local) {
            if !safe_entry_id(&id) {
                continue;
            }
            let md = crate::vfs::metadata(&p).ok();
            if md.is_none() && self.index.get(&id).is_some_and(Meta::local) {
                continue;
            }
            if markdown
                && !self.index.get(&id).is_some_and(|m| m.markdown)
                && locked
                && self.require_markdown_format().is_ok()
            {
                let t = now();
                let m = self.index.entry(id.clone()).or_insert(Meta {
                    created: t,
                    modified: t,
                    ..Default::default()
                });
                m.markdown = true;
                m.name = m.name.take().or(Some("Untitled".into()));
                dirty = true;
            }
            let stamp = md
                .as_ref()
                .and_then(|m| Some((m.modified().ok()?, m.len())));
            let parsed = match self.parsed.get(&id, stamp) {
                Some(c) => c.clone(),
                // Still only in iCloud (#406): listed by its name, read once someone opens it.
                None if crate::vfs::is_dataless(&p) => Parsed {
                    title: self
                        .index
                        .get(&id)
                        .and_then(|m| m.name.clone())
                        .unwrap_or_default(),
                    ..Default::default()
                },
                None => {
                    let rel = self.rel_of(&p);
                    // A refused file whose bytes are as they were is not read again.
                    if let Some(rel) = &rel
                        && stamp.is_some()
                        && self.not_utf8.get(rel).is_some_and(|(was, _)| *was == stamp)
                    {
                        continue;
                    }
                    #[cfg(test)]
                    DOC_READS.with(|n| n.set(n.get() + 1));
                    let text = match crate::vfs::read_to_string(&p) {
                        Ok(t) => t,
                        Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
                            if let Some(rel) = rel {
                                let was = self.index.get(&id).map_or(0, |m| m.modified);
                                let f =
                                    crate::not_utf8::record(&id, &rel, p.clone(), md.as_ref(), was);
                                self.not_utf8.insert(rel, (stamp, f));
                                self.not_utf8_due = true;
                            }
                            continue;
                        }
                        Err(_) => continue,
                    };
                    if let Some(rel) = &rel {
                        self.clear_not_utf8(rel);
                    }
                    let doc = self.parse_doc(&id, &text).unwrap_or_default();
                    let body = doc.plain_text();
                    let parsed = Parsed {
                        delu_id: delu_md::identity_note_id(&text),
                        fingerprint: delu_annot::text_fingerprint(&text),
                        title: doc.title.text.clone(),
                        icon: doc.icon.clone(),
                        body: body.into(),
                        reminders: doc.reminders(),
                        links: doc.doc_links(),
                        files: self.file_refs(&id, &doc),
                        front: self.front_links(&id, &text),
                    };
                    if let Some((t, len)) = stamp {
                        self.parsed.insert(id.clone(), (t, len), parsed.clone());
                    }
                    parsed
                }
            };
            if !self.index.contains_key(&id) {
                let t = md
                    .as_ref()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or_else(now);
                self.index.insert(
                    id.clone(),
                    Meta {
                        created: t,
                        modified: t,
                        ..Default::default()
                    },
                );
                dirty = true;
            }
            let Parsed {
                mut title,
                icon,
                body,
                reminders,
                links,
                ..
            } = parsed;
            if self.index[&id].named_by_file() {
                title = self.markdown_title(&id);
            }
            out.push(Entry {
                id: id.clone(),
                meta: self.index[&id].clone(),
                title,
                icon,
                body,
                reminders,
                links,
                note: None,
                top: String::new(),
            });
        }
        let mut folders: Vec<(&String, &Meta)> = self
            .index
            .iter()
            .filter(|(_, m)| m.folder.is_some())
            .collect();
        folders.sort_by(|a, b| a.0.cmp(b.0));
        for (id, meta) in folders {
            out.push(Entry {
                id: id.clone(),
                meta: meta.clone(),
                title: meta.folder.clone().unwrap_or_default(),
                icon: None,
                body: Default::default(),
                reminders: vec![],
                links: vec![],
                note: None,
                top: String::new(),
            });
        }
        let seen: HashSet<&str> = out.iter().map(|e| e.id.as_str()).collect();
        self.parsed.keep(|id| seen.contains(id));
        // A refusal never outlives the file at its path.
        let left = self.not_utf8.len();
        self.not_utf8.retain(|_, (_, f)| f.path.fs_exists());
        if self.not_utf8.len() != left {
            self.not_utf8_due = true;
        }
        self.rebuild_not_utf8();
        if dirty && locked {
            let _ = self.save_index();
        }
        out
    }

    /// What `list` parsed of `id`'s file, while the file is still the one it parsed (the same modified
    /// time and size `list` keeps it by), else None: the file is read. A copy of the library that
    /// rewrote the file (a rename's links, `relink_files`) drops its own entry only, and a file changed
    /// from outside is not seen by any, so what a move decides from the cache must ask the file, as `list` does.
    fn parsed_as_on_disk(&self, id: &str) -> Option<&Parsed> {
        let md = crate::vfs::metadata(self.path(id)).ok()?;
        self.parsed.get(id, Some((md.modified().ok()?, md.len())))
    }

    /// Rename or move entries (`id`, new relative path): the files on disk
    /// first, then the paths of what is inside moved folders, then the links
    /// that pointed at them or out of them, so no mention breaks.
    fn relocate(&mut self, moves: &[(String, String)]) -> Result<()> {
        let mut plan = self.plan_relocate(moves, &[])?;
        // Written down before a file moves, when links will have to follow: a stop is finished
        // from it (`recover_move_journal`).
        let cands: Vec<String> = self
            .rewrites
            .iter()
            .flat_map(|j| j.cands_ids())
            .chain(plan.job.cands_ids())
            .map(str::to_string)
            .collect();
        let earlier = self.rewrites.as_mut().and_then(|j| j.log.take());
        plan.job.log = Some(self.journal_rename(earlier, moves, &plan.new_rel, &cands)?);
        let mut done: Vec<(PathBuf, PathBuf)> = vec![];
        for (id, to) in moves {
            let from = self.abs(&self.index[id].rel);
            let dest = self.abs(to);
            step("arrive");
            let r = (|| -> Result<()> {
                if let Some(p) = dest.parent() {
                    crate::vfs::create_dir_all(p)?;
                }
                // A change of case only is the same file on macOS and Windows; on a case-sensitive
                // disk (Linux, Android, the web) the other name may be another file (C04-10).
                if same_file_at(&from, &dest) {
                    // Its own name in another case: the same file, renamed in place.
                    crate::vfs::rename(&from, &dest)?;
                } else {
                    crate::vfs::rename_new(&from, &dest).map_err(|e| {
                        if e.kind() == std::io::ErrorKind::AlreadyExists {
                            anyhow::anyhow!("A file with this name is already there: {to}")
                        } else {
                            e.into()
                        }
                    })?;
                }
                Ok(())
            })();
            if let Err(e) = r {
                for (a, b) in done.iter().rev() {
                    let _ = crate::vfs::rename(b, a);
                }
                // The gesture's earlier moves still have their links to follow.
                if let Some(log) = plan.job.log.take() {
                    match &mut self.rewrites {
                        Some(j) => j.log = Some(log),
                        None => self.drop_rename_journal(log),
                    }
                }
                return Err(name_locked(e, &from, &dest));
            }
            done.push((from, dest));
        }
        if let Some(log) = &mut plan.job.log {
            self.journal_renamed(log);
        }
        self.land_relocate(plan)
    }

    /// What moving `moves` comes to, from the index and the links as listed: nothing is written.
    /// `others`: what else moves that the index has no entry for, (path, new path).
    fn plan_relocate(
        &self,
        moves: &[(String, String)],
        others: &[(String, String)],
    ) -> Result<Moving> {
        anyhow::ensure!(!self.flat, "An old-format library has no real folders");
        let left: Vec<String> = moves
            .iter()
            .filter_map(|(id, _)| self.index.get(id)?.parent.clone())
            .collect();
        let mut new_rel: HashMap<String, String> = HashMap::new();
        let mut dirs: Vec<(String, String)> = vec![];
        for (id, to) in moves {
            let m = self
                .index
                .get(id)
                .ok_or_else(|| anyhow::anyhow!("This page or folder is no longer here"))?;
            anyhow::ensure!(
                !m.local(),
                "A file opened on its own is copied into a folder, not moved"
            );
            if m.folder.is_some() {
                anyhow::ensure!(
                    *to != m.rel && !to.starts_with(&format!("{}/", m.rel)),
                    "A folder can't move into itself or a folder inside it"
                );
                let prefix = format!("{}/", m.rel);
                for (k, c) in &self.index {
                    if let Some(rest) = c.rel.strip_prefix(&prefix)
                        && !c.local()
                    {
                        new_rel.insert(k.clone(), format!("{to}/{rest}"));
                    }
                }
                dirs.push((prefix, to.clone()));
            }
            new_rel.insert(id.clone(), to.clone());
        }
        // Documents whose links may change: the moved ones (links out of
        // them are relative to where they are) and those mentioning one.
        let affected: HashSet<&str> = new_rel.keys().map(String::as_str).collect();
        // Plain links to files (`[报告](附件/报告.pdf)`, in Markdown too) are
        // paths as well: where what moved went, a document or anything in a moved folder.
        let old_rel: HashMap<String, String> = new_rel
            .iter()
            .map(|(k, to)| (self.index[k].rel.clone(), to.clone()))
            .chain(others.iter().cloned())
            .collect();
        // The same, asked of a path from the top (`relink::Rewrite::moved` asks of a whole one).
        let goes = |p: &str| {
            old_rel.get(p).cloned().or_else(|| {
                dirs.iter()
                    .find_map(|(d, to)| p.strip_prefix(d.as_str()).map(|r| format!("{to}/{r}")))
            })
        };
        // Where what moves was, by id (the index says where it is, from the rename on).
        let was_at: HashMap<String, PathBuf> = new_rel
            .keys()
            .map(|k| (k.clone(), self.abs(&self.index[k].rel)))
            .collect();
        // (id, path before, path after) of what moves: what the ledger knows a rewrite by.
        let gesture: Vec<(String, String, String)> = new_rel
            .iter()
            .map(|(k, to)| (k.clone(), self.index[k].rel.clone(), to.clone()))
            .filter(|(_, from, to)| from != to)
            .collect();
        // `[[…]]` links in Markdown files name a page, by name, by its path in the vault or from the
        // file (Obsidian's three ways): one naming what moves reads elsewhere now (#522), in any
        // folder of the vault, the library when it has none. Cheap first, from the links as listed:
        // the last part of the name is a moving page's file name, or the file moves and the link goes
        // from it (`./`, `../`).
        let stems: HashSet<String> = new_rel
            .keys()
            .filter(|k| self.index[*k].folder.is_none())
            .map(|k| self.index[k].rel.as_str())
            .filter_map(|rel| {
                Path::new(rel)
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_lowercase())
            })
            // A `[[…]]` names what is no page with its extension.
            .chain(
                others
                    .iter()
                    .map(|(from, _)| base_name(from).to_lowercase()),
            )
            .collect();
        // An Obsidian vault set not to update links when a file moves (`alwaysUpdateLinks` false)
        // keeps its `[[…]]` as they are, as Obsidian would; one per vault, read once.
        let mut set: HashMap<PathBuf, bool> = HashMap::new();
        let mut updates = |k: &str| -> bool {
            let (_, vault) = self.link_vault(k);
            *set.entry(vault).or_insert_with_key(|v| {
                crate::markdown::obsidian_setting(v, "alwaysUpdateLinks").and_then(|x| x.as_bool())
                    != Some(false)
            })
        };
        let target_of = |raw: &str| -> String {
            // (an embed read as a link, `delu-wiki:!x`, names its page as `x`)
            let raw = raw.strip_prefix('!').unwrap_or(raw);
            raw[..raw.find(['#', '|']).unwrap_or(raw.len())]
                .trim()
                .to_string()
        };
        // What is left to do once the files have moved (`relink::Rewrite`): the links of each file that has
        // one, by the link index and the moves, with no file read yet.
        let mut job = relink::Rewrite {
            // The files that move, by their paths, for the links to follow them (`relink::retarget`).
            moves: relink::Moves::new(
                new_rel
                    .iter()
                    .filter(|(k, _)| self.index[*k].folder.is_none())
                    .map(|(k, to)| (self.index[k].rel.clone(), to.clone()))
                    .chain(others.iter().cloned())
                    .collect(),
            ),
            stems,
            shifts: vec![relink::Shift {
                files: old_rel
                    .iter()
                    .map(|(from, to)| (self.abs(from), self.abs(to)))
                    .collect(),
                dirs: dirs
                    .iter()
                    .map(|(d, to)| (self.abs(d), self.abs(to)))
                    .collect(),
            }],
            was_at,
            gesture,
            ..Default::default()
        };
        // Files an earlier move of this gesture has still to rewrite are read as they are on disk, not as
        // the link index has them.
        let unread: HashSet<&str> = self.rewrites.iter().flat_map(|j| j.cands_ids()).collect();
        // Only files with something to rewrite are looked at: a mention, link or picture is written
        // relative to its file (a DocxXML page's pictures to the library), so inside a folder
        // that moves whole, what points inside it reads the same afterwards.
        let mut cands = vec![];
        for (k, m) in &self.index {
            if m.folder.is_some() || m.local() || !m.kind.is_doc() {
                continue;
            }
            let (here, dir, parsed) = (
                affected.contains(k.as_str()),
                parent_rel(&m.rel),
                self.parsed_as_on_disk(k)
                    .filter(|_| !unread.contains(k.as_str())),
            );
            let to = new_rel.get(k).map_or(dir, |r| parent_rel(r));
            let after = |id: &str| {
                new_rel
                    .get(id)
                    .or_else(|| self.index.get(id).map(|m| &m.rel))
            };
            let mentions = !m.markdown
                && parsed.is_none_or(|p| {
                    p.links.iter().any(|l| {
                        self.index
                            .get(&l.target)
                            .zip(after(&l.target))
                            .is_some_and(|(t, now)| {
                                layout::relative(dir, &t.rel) != layout::relative(to, now)
                            })
                    })
                });
            // Links to files and the pictures not in `.assets` (`file_refs`), as paths from the file.
            let files = parsed.is_none_or(|p| {
                p.files.iter().any(|h| {
                    if here {
                        layout::rebase_link(dir, to, h, &goes).is_some()
                    } else {
                        layout::link_path(dir, h).is_some_and(|t| goes(&t).is_some())
                    }
                })
            });
            let wikis = m.markdown
                && parsed.is_none_or(|p| {
                    p.files
                        .iter()
                        .filter_map(|h| h.strip_prefix("delu-wiki:"))
                        .any(|raw| job.hit(&target_of(raw), here))
                        || p.front.iter().any(|name| job.hit(name, here))
                })
                && updates(k);
            if !mentions && !files && !wikis {
                continue;
            }
            let vault = if wikis {
                self.link_vault(k).0
            } else {
                String::new()
            };
            cands.push(relink::Cand::new(k, (files, mentions, wikis), vault));
        }
        // The library as it was before the gesture, to look each `[[…]]` up in, when some file has one.
        let earlier = self.rewrites.as_ref();
        if cands.iter().any(relink::Cand::wikis) && earlier.is_none_or(|j| j.names.is_none()) {
            let files: Vec<std::borrow::Cow<'_, str>> = self
                .index
                .iter()
                .filter(|(_, m)| m.folder.is_none() && !m.local() && !m.rel.is_empty())
                .map(|(k, m)| {
                    earlier
                        .and_then(|j| j.was_at.get(k))
                        .and_then(|p| crate::paths::portable_in(p, &self.top_dir))
                        .map_or_else(|| m.rel.as_str().into(), Into::into)
                })
                .collect();
            job.names = Some(relink::Names::new(
                files
                    .iter()
                    .map(AsRef::as_ref)
                    .chain(others.iter().map(|(from, _)| from.as_str())),
            ));
        }
        job.cands = cands;
        // What the folder order names by file or title, before the files and the index change.
        let named: Vec<(String, String, String)> = new_rel
            .iter()
            .filter_map(|(k, to)| {
                let m = self.index.get(k)?;
                (m.folder.is_none() && m.rel != *to).then(|| {
                    (
                        m.rel.clone(),
                        stem_of(base_name(&m.rel)).to_string(),
                        to.clone(),
                    )
                })
            })
            .collect();
        // And the folders that move or are renamed: their own lines, where they stand.
        let named_dirs: Vec<(String, String)> = moves
            .iter()
            .filter_map(|(id, to)| {
                let m = self.index.get(id)?;
                (m.folder.is_some() && m.rel != *to).then(|| (m.rel.clone(), to.clone()))
            })
            .collect();
        Ok(Moving {
            job,
            new_rel,
            dirs,
            named,
            named_dirs,
            left,
        })
    }

    /// The files of `plan` are where they are going: the index, the folder order and the links follow.
    fn land_relocate(&mut self, plan: Moving) -> Result<()> {
        let Moving {
            job,
            new_rel,
            dirs,
            named,
            named_dirs,
            left,
        } = plan;
        for (k, rel) in &new_rel {
            if let Some(m) = self.index.get_mut(k) {
                m.rel = rel.clone();
            }
        }
        // Files of kinds this build does not know went with their folders.
        self.foreign = std::mem::take(&mut self.foreign)
            .into_iter()
            .map(|(k, a)| {
                (
                    dirs.iter()
                        .find_map(|(p, to)| {
                            k.strip_prefix(p.as_str())
                                .map(|rest| format!("{to}/{rest}"))
                        })
                        .unwrap_or(k),
                    a,
                )
            })
            .collect();
        derive_tree(&mut self.index);
        step("order");
        self.follow_folder_order(&named, &named_dirs);
        self.keep_emptied(left);
        step("index");
        let saved = self.save_index();
        // The links that follow, read now the files are where they are going: a file at a time, each
        // under a lock of its own when the caller has let go of the library's (`deferring`: a rename,
        // a move, an undo, which take theirs themselves), else here, under the caller's.
        if self.deferring {
            match &mut self.rewrites {
                Some(earlier) => earlier.then(job),
                None => self.rewrites = Some(job),
            }
        } else {
            self.relink_files(job, true);
        }
        saved
    }

    /// `.delu/folder-order` names notes by file or by title; a note that moved or was renamed is
    /// named by its new file (or title) there, so the order outlives a reload. `moved`: (old rel,
    /// old title, new rel). Best effort: a library without the file, or one that cannot be
    /// written, is left as it is.
    fn follow_folder_order(
        &mut self,
        moved: &[(String, String, String)],
        dirs: &[(String, String)],
    ) {
        let path = self.top_dir.join(".delu/folder-order");
        let Ok(text) = crate::vfs::read_to_string(&path) else {
            return;
        };
        let (out, changed) = rewrite_folder_order(&text, moved, dirs);
        if changed && let Err(e) = write_atomic_then(&path, out.as_bytes(), false) {
            self.warnings
                .push(format!("Could not update folder order: {e}"));
        }
    }

    /// The folders (`parents`, by id) a move or deletion made here left with nothing in
    /// them are `kept`: still shown, as the Finder shows them. The caller writes the index.
    fn keep_emptied(&mut self, parents: impl IntoIterator<Item = String>) {
        if self.flat {
            return;
        }
        for p in parents {
            let Some(dir) = self
                .index
                .get(&p)
                .filter(|m| m.folder.is_some() && !m.local() && !m.kept)
                .map(|m| format!("{}/", m.rel))
            else {
                continue;
            };
            if self
                .index
                .values()
                .any(|m| !m.local() && m.rel.starts_with(&dir))
            {
                continue;
            }
            if let Some(m) = self.index.get_mut(&p) {
                m.kept = true;
            }
        }
    }

    /// A title change renames the file (and keeps the links to it); outside
    /// the library a Markdown file is renamed beside itself, kept as it is
    /// when the name is taken. An empty title renames nothing. `renamed`: the
    /// title was just changed (not a save of the same title), so a name numbered
    /// because it was taken drops its number once the name is free again (#358).
    ///
    /// The editor calls this once, when the person is done with the title, never
    /// while they type it ([`Self::save_editor_titled`]).
    fn follow_title(&mut self, id: &str, title: &str, renamed: bool) -> Result<()> {
        let Some(m) = self.index.get(id) else {
            return Ok(());
        };
        // An attachment's name is what its page's card points at: a new title changes only its words.
        if m.attachment() || title.trim().is_empty() {
            return Ok(());
        }
        if let Some(old) = m.path.clone().map(PathBuf::from) {
            let name = layout::local_name_for(title);
            let name = name.as_str();
            if name.is_empty() {
                return Ok(());
            }
            let ext = old
                .extension()
                .map(|e| e.to_string_lossy().into_owned())
                .unwrap_or_else(|| "md".into());
            let new = old.with_file_name(format!("{name}.{ext}"));
            if new == old {
                return Ok(());
            }
            // L6: `rename_new` refuses in the rename itself where the system
            // can, so a file created after the name was found free (another
            // app, a sync service) is never replaced; taken name, keep ours.
            match crate::vfs::rename_new(&old, &new) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Ok(()),
                Err(e) => return Err(e.into()),
            }
            if let Some(m) = self.index.get_mut(id) {
                m.path = Some(new.to_string_lossy().into_owned());
            }
            return Ok(());
        }
        if self.flat {
            // The old layout: names live in the index.
            let Some(m) = self.index.get_mut(id) else {
                return Ok(());
            };
            if m.folder.is_some() {
                m.folder = Some(title.to_string());
            } else if m.named_by_file() {
                m.name = Some(title.to_string());
            }
            return Ok(());
        }
        let base = file_name_for(title);
        if let Some(folder) = self.folder_of_note(id) {
            return self.follow_note_title(id, &folder, &base);
        }
        let rel = m.rel.clone();
        let dir = parent_rel(&rel).to_string();
        let name = base_name(&rel);
        let ext = m.folder.is_none().then(|| ext_of(m).to_string());
        let stem = if ext.is_some() { stem_of(name) } else { name };
        let free = |s: &Self| s.free_name(&dir, &base, ext.as_deref(), Some(id));
        let to = if layout::name_fits(stem, &base) {
            // Numbered because the name was taken: kept unless the plain name is free again.
            if stem == base || !renamed {
                return Ok(());
            }
            let to = free(self);
            if ext.as_ref().map_or(to.as_str(), |_| stem_of(&to)) != base {
                return Ok(());
            }
            to
        } else {
            free(self)
        };
        self.relocate(&[(id.to_string(), join_rel(&dir, &to))])
    }

    /// `list`'s write lock; without it, what it found is not written down.
    fn lock_for_list(&mut self) -> Option<WriteLock> {
        // The day's clean-up under its own lock, before `begin_write` reads what it wrote.
        if self.clean_due == Some(true) && self.batch.lock.is_none() {
            self.clean_due = None;
            if let Err(e) = self.clean_meta() {
                self.warnings
                    .push(format!("Could not clean up the note index: {e}"));
            }
        }
        match self.begin_write() {
            Ok(lock) => Some(lock),
            Err(e) => {
                self.warnings
                    .push(format!("Could not lock the library: {e}"));
                None
            }
        }
    }

    /// Whether what this library keeps about `id` is worth following to a new path: FORMAT 5's
    /// pages found on disk and never changed here have no record, only the id their path gives,
    /// which they get again where they are now.
    fn kept(&self, id: &str) -> bool {
        !self.v5 || self.merged.borrow().items.contains_key(id)
    }

    /// The pages and folders at `rel` (one, unless the index is damaged).
    pub fn ids_at(&self, rel: &str) -> Vec<String> {
        self.index
            .iter()
            .filter(|(_, m)| !m.local() && m.rel == rel)
            .map(|(k, _)| k.clone())
            .collect()
    }

    fn inodes_file(&self) -> PathBuf {
        crate::file_ids::file(&self.internal(), &self.me.id)
    }

    /// `id`'s file as this library just wrote it: a save writes a new file (a new number), which
    /// a rename in the Finder after the app quits must still be known by.
    fn note_file(&mut self, id: &str) {
        let Some(m) = self.index.get(id).filter(|m| !m.local()) else {
            return;
        };
        let (rel, p) = (m.rel.clone(), self.path(id));
        if let Some(f) = crate::vfs::metadata(&p)
            .ok()
            .and_then(|md| crate::file_ids::of(&p, &md))
        {
            self.inodes
                .insert(id.to_string(), crate::file_ids::Seen { path: rel, id: f });
            self.inodes_due.set(true);
        }
    }

    /// `inodes` written, when it changed (`.delu/library/local/`: this computer's alone, no lock).
    fn save_inodes(&self) {
        // A library whose folder is gone is never made anew by this.
        if self.slim || self.flat || !self.inodes_due.get() || !self.internal().fs_is_dir() {
            return;
        }
        // Best effort: not written, it is tried again after the next listing (what it costs is a rename not followed).
        if crate::file_ids::save(&self.inodes_file(), &self.inodes).is_ok() {
            self.inodes_due.set(false);
        }
    }

    /// Every page's and folder's path in the library, by id (本机文件 left out).
    pub fn paths(&self) -> HashMap<String, String> {
        self.index
            .iter()
            .filter(|(_, m)| !m.local())
            .map(|(k, m)| (k.clone(), m.rel.clone()))
            .collect()
    }

    /// Files and folders moved on disk by another library (a top-level folder nested in this one,
    /// or holding it), each (where it was, where it is): what this one keeps about them goes along
    /// to the new path, under the same ids, as a move here writes it (FORMAT 6: a new `path`).
    /// One moved out of this library is left to the next `list` (it is gone from here). Whether
    /// anything changed.
    pub fn follow_paths(&mut self, moves: &[(PathBuf, PathBuf)]) -> Result<bool> {
        if self.flat || moves.is_empty() {
            return Ok(false);
        }
        let _lock = self.begin_write()?;
        let rel = |p: &Path| {
            p.strip_prefix(&self.top_dir).ok().map(|r| {
                r.components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/")
            })
        };
        let by_rel: HashMap<&str, &String> = self
            .index
            .iter()
            .filter(|(_, m)| !m.local())
            .map(|(k, m)| (m.rel.as_str(), k))
            .collect();
        let found: Vec<(String, String)> = moves
            .iter()
            .filter_map(|(a, b)| {
                let (a, b) = (rel(a)?, rel(b)?);
                if a.is_empty() || b.is_empty() || a == b {
                    return None;
                }
                Some(((*by_rel.get(a.as_str())?).clone(), b))
            })
            .filter(|(id, _)| self.kept(id))
            .collect();
        if found.is_empty() {
            return Ok(false);
        }
        for (id, b) in &found {
            if let Some(m) = self.index.get_mut(id) {
                m.rel = b.clone();
            }
        }
        derive_tree(&mut self.index);
        self.parsed.clear();
        self.save_index()?;
        self.writes.set(self.writes.get() + 1);
        Ok(true)
    }

    /// Goes up with every write (and `list`): a `tree_writer` listing off the main
    /// thread is taken over (`adopt`) only when this did not move meanwhile.
    pub fn writes(&self) -> u64 {
        self.writes.get()
    }

    /// The files the last list (or an open) refused as non-UTF-8, sorted by path.
    /// Empty when there are none. Never tries to read or decode them again.
    pub fn not_utf8(&self) -> &[crate::not_utf8::NotUtf8File] {
        &self.not_utf8_list
    }

    /// The refusal for a note id, for the pre-open check.
    pub fn not_utf8_for(&self, id: &str) -> Option<&crate::not_utf8::NotUtf8File> {
        self.not_utf8_list.iter().find(|f| f.id == id)
    }

    /// Records that `id`'s bytes are not UTF-8, without reading them: for an open that
    /// failed outside the list (`Store::load`'s [`NotUtf8`](crate::not_utf8::NotUtf8)).
    /// The index gives its path and name; `metadata` the stamp. `None` for an id the
    /// index does not know.
    pub fn mark_not_utf8(&mut self, id: &str) -> Option<crate::not_utf8::NotUtf8File> {
        let meta = self.index.get(id)?.clone();
        let path = self.path(id);
        let rel = self.refusal_rel(&meta, &path);
        if rel.is_empty() {
            return None;
        }
        let md = crate::vfs::metadata(&path).ok();
        let stamp = md
            .as_ref()
            .and_then(|m| Some((m.modified().ok()?, m.len())));
        let f = crate::not_utf8::record(id, &rel, path, md.as_ref(), meta.modified);
        self.not_utf8.insert(rel, (stamp, f.clone()));
        self.not_utf8_due = true;
        self.rebuild_not_utf8();
        Some(f)
    }

    /// Whether `id`'s file on disk is not UTF-8, for a save that must not write over it
    /// (an editor with unsaved text is never read by `refresh_external`). The refusal is
    /// recorded, so a second look at the same bytes reads nothing; `None` when it is text.
    pub fn probe_not_utf8(&mut self, id: &str) -> Option<crate::not_utf8::NotUtf8File> {
        let meta = self.index.get(id)?.clone();
        let path = self.path(id);
        let rel = self.refusal_rel(&meta, &path);
        if rel.is_empty() {
            return None;
        }
        let stamp = crate::vfs::metadata(&path)
            .ok()
            .and_then(|m| Some((m.modified().ok()?, m.len())));
        if stamp.is_some()
            && self
                .not_utf8
                .get(&rel)
                .is_some_and(|(was, _)| *was == stamp)
        {
            return self.not_utf8.get(&rel).map(|(_, f)| f.clone());
        }
        match self.read_doc_text(id) {
            Err(e) if e.downcast_ref::<crate::not_utf8::NotUtf8>().is_some() => {
                self.mark_not_utf8(id)
            }
            _ => None,
        }
    }

    /// The file at `rel` read again as UTF-8: its refusal (if any) goes.
    fn clear_not_utf8(&mut self, rel: &str) {
        if self.not_utf8.remove(rel).is_some() {
            self.not_utf8_due = true;
        }
    }

    /// `not_utf8_list` built again when the set moved.
    fn rebuild_not_utf8(&mut self) {
        if !self.not_utf8_due {
            return;
        }
        self.not_utf8_due = false;
        let mut list: Vec<crate::not_utf8::NotUtf8File> =
            self.not_utf8.values().map(|(_, f)| f.clone()).collect();
        list.sort_by(|a, b| a.rel.cmp(&b.rel).then_with(|| a.name.cmp(&b.name)));
        self.not_utf8_list = list;
    }

    /// `p`'s path relative to the library, `/`-separated; `None` outside it.
    fn rel_of(&self, p: &Path) -> Option<String> {
        let rel = p.strip_prefix(&self.top_dir).ok()?;
        Some(
            rel.components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/"),
        )
    }

    /// The key and row title of a refused file: its `rel` in the library; a 本机文件's own
    /// path (it has none); the old layout's path relative to the library.
    fn refusal_rel(&self, meta: &Meta, p: &Path) -> String {
        if !meta.rel.is_empty() {
            return meta.rel.clone();
        }
        if let Some(local) = &meta.path {
            return local.clone();
        }
        self.rel_of(p).unwrap_or_default()
    }

    /// All documents found on disk. Files and folders made in the Finder are
    /// picked up; entries whose files are gone are dropped.
    pub fn list(&mut self) -> Vec<Entry> {
        self.list_with(None, true)
    }

    /// The library's folders and files as `list` reads them.
    fn walk(&mut self) -> layout::Scan {
        // What `list` read before is ours (the cache keeps nothing else); the rest is looked at once.
        let (index, parsed, checked) = (&self.index, &self.parsed, &mut self.checked);
        let mut read: Option<HashSet<&str>> = None;
        layout::scan(&self.top_dir, &mut |rel, path, kind, md| {
            let stamp = || {
                crate::vfs::metadata(path)
                    .ok()
                    .and_then(|m| Some((m.modified().ok()?, m.len())))
            };
            match checked.get(rel) {
                Some(None) => return true,
                Some(Some(was)) if Some(*was) == stamp() => return false,
                _ => {}
            }
            let read = read.get_or_insert_with(|| {
                parsed
                    .ids()
                    .filter_map(|id| index.get(id))
                    .map(|m| m.rel.as_str())
                    .collect()
            });
            let ok = read.contains(rel) || crate::shown::ours(path, kind, md);
            checked.insert(rel.to_string(), if ok { None } else { stamp() });
            ok
        })
    }

    /// Where the index has every page and folder, as one number: `list` sees from it whether
    /// a write moved anything while it walked the folders.
    fn paths_stamp(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut rels: Vec<(&str, &str)> = self
            .index
            .iter()
            .map(|(k, m)| (k.as_str(), m.rel.as_str()))
            .collect();
        rels.sort_unstable();
        let mut h = std::collections::hash_map::DefaultHasher::new();
        rels.hash(&mut h);
        h.finish()
    }

    /// `list`, counting into `progress` as it goes. With `parse` off a
    /// document `list` has not read yet is listed by its file's name, the way
    /// one still in iCloud is, and read on a later `list` (本机文件 are read
    /// anyway: there are few, and one may be opening right now).
    pub fn list_with(&mut self, progress: Option<&ListProgress>, parse: bool) -> Vec<Entry> {
        if self.flat {
            let lock = self.lock_for_list();
            return self.list_flat(lock.is_some());
        }
        // Walked before the lock is taken: a big folder's walk holds up no one's save.
        let paths = self.paths_stamp();
        let mut found = self.walk();
        #[cfg(test)]
        if let Some(meanwhile) = AFTER_WALK.with(|h| h.borrow_mut().take()) {
            meanwhile();
        }
        let _lock = self.lock_for_list();
        // A write made meanwhile (a `tree_writer` renaming or moving a page, another window,
        // another device's sync) can have moved files while the walk went on: the index it
        // saved, read under the lock, then names pages at paths the walk did not see, or the
        // walk saw a file where the index does not have it yet. Read as is, a moved page would
        // be dropped and listed again under the id its new path gives. Walked again under the
        // lock, the disk and the index agree.
        if self.paths_stamp() != paths {
            found = self.walk();
        }
        let mut disk = self.to_disk();
        let mut keys: HashSet<String> = found.dirs.iter().map(|d| format!("{d}/")).collect();
        keys.extend(found.docs.iter().cloned());
        keys.extend(found.pending.iter().cloned());
        // A folder with nothing listed in it shows only when the user made it here (or
        // pinned or renamed it, or emptied it here: `Meta::kept`): a found one has the id its path gives.
        let users =
            |k: &str, a: &Attached| !self.v5 || a.id != meta::path_id(k) || a.pinned || a.kept;
        for d in &found.empty {
            let k = format!("{d}/");
            if !disk.get(&k).is_some_and(|a| users(&k, a)) {
                continue;
            }
            let mut up = d.as_str();
            loop {
                keys.insert(format!("{up}/"));
                match up.rsplit_once('/') {
                    Some((p, _)) => up = p,
                    None => break,
                }
            }
        }
        let hidden = found.hider();
        if self.v6 && _lock.is_some() && self.revive(&disk, &keys) {
            disk = self.to_disk();
        }
        // Renamed or moved where this library did not do it (the Finder, a top-level folder nested
        // in or holding this one): a file found at a new path that is one listed here before, by
        // its inode, keeps its id and all it had (pins, order …). One whose inode changed since
        // (saved meanwhile through another library: a save writes a new file) is found anew.
        let mut renamed: Vec<(String, String)> = vec![];
        let mut renamed_ids: Vec<String> = vec![];
        if !found.partial && !self.inodes.is_empty() {
            let fresh: HashMap<(u64, u64), (&String, crate::file_ids::FileId)> = keys
                .iter()
                .filter(|k| !disk.contains_key(*k))
                .filter_map(|k| {
                    let p = self.abs(k.trim_end_matches('/'));
                    let f = crate::file_ids::of(&p, &crate::vfs::metadata(&p).ok()?)?;
                    Some(((f.dev, f.ino), (k, f)))
                })
                .collect();
            if !fresh.is_empty() {
                for (k, a) in &disk {
                    if keys.contains(k) || hidden(k) || !self.kept(&a.id) {
                        continue;
                    }
                    // The same number on the same disk is not enough: a deleted file's goes to the next one made.
                    let Some(was) = self.inodes.get(&a.id) else {
                        continue;
                    };
                    if let Some((new, _)) =
                        fresh.get(&(was.id.dev, was.id.ino)).filter(|(n, now)| {
                            was.id.same_file(now) && n.ends_with('/') == k.ends_with('/')
                        })
                    {
                        renamed.push((k.clone(), (*new).clone()));
                    }
                }
            }
        }
        for (old, new) in &renamed {
            if let Some(a) = disk.remove(old) {
                renamed_ids.push(a.id.clone());
                disk.insert(new.clone(), a);
            }
        }
        let mut left_out = HashSet::new();
        let mut gone = vec![];
        if !found.partial {
            // Not here (yet, or gone outside the app): left out, not removed, so
            // another device's entry for a file still on its way keeps its settings.
            // Here but not shown (`Scan::hider`): kept as it is, only not listed.
            // FORMAT 6: one whose file was here, where it is still expected, is
            // gone (deleted outside the app) and gets a tombstone.
            let (seen, here, v6) = (self.seen.get_mut(), &self.here.seen, self.v6);
            disk.retain(|k, a| {
                keys.contains(k) || hidden(k) || {
                    seen.remove(&a.id);
                    if v6 && here.get(&a.id) == Some(k) {
                        gone.push((a.id.clone(), k.clone()))
                    } else {
                        left_out.insert(k.clone());
                    }
                    false
                }
            });
        }
        let disk_left_out = !left_out.is_empty();
        // `dirty`: paths of notes already known changed or vanished (below). A merely
        // added key is not dirty: no existing note moved, so its parsed entry (checked
        // by stamp in the loop) still holds, and clearing it would re-read the whole
        // library for one external addition.
        // (Notes pointing at an added path are still dropped selectively below: a
        // DocxXML link's resolved id is baked at parse, so it cannot see the new note.)
        let mut added_paths: Vec<String> = vec![];
        let mut added_ids: Vec<String> = vec![];
        let mut added = false;
        let dirty = disk_left_out || !gone.is_empty() || !renamed.is_empty();
        // Ids already in use or held, and where each record says its page is.
        let mut taken: Option<(HashSet<String>, HashMap<String, String>)> = None;
        for key in &keys {
            if disk.contains_key(key) {
                continue;
            }
            let t = crate::vfs::metadata(self.abs(key.trim_end_matches('/')))
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or_else(now);
            // A file: made when the system says it was (`vfs::file_times`), else at its last change.
            let made = if key.ends_with('/') {
                t
            } else {
                crate::vfs::file_times(&self.abs(key)).map_or(t, |(made, _)| made)
            };
            // Found by every device alike: the same id on each (sync.md 3.3).
            let id = if self.v5 {
                // A note renamed since it was found keeps the id its old name gave, whether its
                // file is here or not: a new file there takes the next one, again the same on
                // every device. The same name gets it back. What is in the 回收站 is not asked, so
                // that devices yet to get each other's records of it still give one id.
                let (taken, held) = taken.get_or_insert_with(|| {
                    let here = disk.values().map(|a| a.id.clone()).collect::<HashSet<_>>();
                    let held = self
                        .merged
                        .borrow()
                        .held_paths()
                        .into_iter()
                        .map(|(id, p)| (id.into(), p.into()))
                        .collect();
                    (here, held)
                });
                let mut id = meta::path_id(key);
                let mut n = 1;
                while held.get(&id).is_some_and(|p| p != key) || !taken.insert(id.clone()) {
                    n += 1;
                    id = meta::path_id(&format!("{key}\n{n}"));
                }
                id
            } else {
                String::new()
            };
            self.found.get_mut().insert(id.clone());
            disk.insert(
                key.clone(),
                Attached {
                    id: id.clone(),
                    created: made,
                    modified: t,
                    ..Attached::of(&id, &Meta::default())
                },
            );
            added = true;
            added_paths.push(key.trim_end_matches('/').to_string());
            added_ids.push(id);
        }
        if dirty || added {
            let local = self.local_state();
            let fresh = self.from_disk(&disk, &local);
            self.index = fresh;
            // Paths added, moved or vanished: links parsed before may point elsewhere
            // now, and a link that dangled may now resolve (a DocxXML link's target id is
            // baked at parse). Drop only the entries that can have gone stale, and read
            // those again in the loop: the moved or vanished notes themselves, and notes
            // whose parsed links or file references point at a changed path (old or new).
            // Everything else stands by stamp (its paths did not move, and nothing it
            // points at changed), so one external add or rename does not re-read the
            // library. A `[[…]]`-only embedder needs no re-read: its raw link text is
            // matched by name against the listing as it now stands.
            let changed_paths: HashSet<String> = renamed
                .iter()
                .flat_map(|(old, new)| [old.trim_end_matches('/'), new.trim_end_matches('/')])
                .map(str::to_string)
                .chain(
                    gone.iter()
                        .map(|(_, p)| p.trim_end_matches('/').to_string()),
                )
                .chain(left_out.iter().map(|p| p.trim_end_matches('/').to_string()))
                .chain(added_paths.iter().cloned())
                .collect();
            let changed_ids: HashSet<&str> = renamed_ids
                .iter()
                .map(String::as_str)
                .chain(gone.iter().map(|(id, _)| id.as_str()))
                .chain(added_ids.iter().map(String::as_str))
                .collect();
            let stale: Vec<String> = self.parsed.matching(|id, p| {
                changed_ids.contains(id)
                    || p.links.iter().any(|l| {
                        changed_ids.contains(l.target.as_str()) || changed_paths.contains(&l.target)
                    })
                    || p.files.iter().any(|h| {
                        let dir = self
                            .index
                            .get(id)
                            .map(|m| parent_rel(&m.rel))
                            .unwrap_or_default();
                        layout::link_path(dir, h).is_some_and(|t| changed_paths.contains(&t))
                    })
            });
            for id in stale {
                self.parsed.stale(&id);
            }
        }
        let pending: HashSet<&str> = found.pending.iter().map(String::as_str).collect();
        // A folder that could not be read keeps what was listed in it.
        let shown = |k: &str| keys.contains(k) || (found.partial && !hidden(k));
        let mut out = vec![];
        let mut reparsed = false;
        // Those not looked at now (not downloaded yet, in a folder that could not be read) keep what they had.
        let mut inodes: BTreeMap<String, crate::file_ids::Seen> = self
            .inodes
            .iter()
            .filter(|(id, _)| self.index.get(*id).is_some_and(|m| !m.local()))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let mut ids: Vec<String> = self
            .index
            .iter()
            .filter(|(_, m)| m.folder.is_none())
            .map(|(k, _)| k.clone())
            .collect();
        ids.sort();
        if let Some(p) = progress {
            p.total
                .fetch_add(ids.len(), std::sync::atomic::Ordering::Relaxed);
        }
        for id in ids {
            if let Some(p) = progress {
                p.done.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            let m = &self.index[&id];
            if !m.local() && !shown(&m.rel) {
                continue;
            }
            let p = self.path(&id);
            if m.local() && !p.fs_exists() {
                continue;
            }
            if !m.local() && pending.contains(m.rel.as_str()) && !p.fs_exists() {
                // Not downloaded yet: listed by its name, read once it is here.
                if let Some(ph) = layout::placeholder(&p) {
                    layout::download(&ph);
                }
                let title = stem_of(base_name(&m.rel)).to_string();
                out.push(Entry {
                    id: id.clone(),
                    meta: m.clone(),
                    title,
                    icon: None,
                    body: Default::default(),
                    reminders: vec![],
                    links: vec![],
                    note: None,
                    top: String::new(),
                });
                continue;
            }
            // The device files name the times a save wrote; a file only named there for a pin
            // (a theme, an order) has none, and the file's own must stand: a missing time is not
            // 1970 (QA 49 A4).
            let mut meta = m.clone();
            let md = crate::vfs::metadata(&p).ok();
            if !meta.local()
                && let Some(f) = md
                    .as_ref()
                    .and_then(|md| crate::file_ids::look(self.inodes.get(&id), &meta.rel, &p, md))
            {
                inodes.insert(id.clone(), f);
            }
            let stamp = md
                .as_ref()
                .and_then(|m| Some((m.modified().ok()?, m.len())));
            // The listing's entry takes the file's time; the index keeps what the device files
            // say (0 for a pin-only item), so this derived time is never written back into them:
            // a device-file write here made the next list load the metadata again (main CI).
            if meta.modified == 0
                && let Some((t, _)) = stamp
                && let Ok(secs) = t.duration_since(UNIX_EPOCH)
            {
                meta.modified = secs.as_secs();
            }
            if meta.created == 0 {
                meta.created = crate::vfs::file_times(&p).map_or(meta.modified, |(made, _)| made);
            }
            let parsed = match self.parsed.get(&id, stamp) {
                Some(c) => c.clone(),
                // Still only in iCloud (#406): listed by its name, read once
                // someone opens it; reading it here would download the library.
                None if crate::vfs::is_dataless(&p) || (!parse && !meta.local()) => Parsed {
                    title: stem_of(base_name(&meta.rel)).to_string(),
                    ..Default::default()
                },
                None => {
                    let rel = self.refusal_rel(&meta, &p);
                    // A refused file whose bytes are as they were is not read again.
                    if stamp.is_some()
                        && self
                            .not_utf8
                            .get(&rel)
                            .is_some_and(|(was, _)| *was == stamp)
                    {
                        continue;
                    }
                    #[cfg(test)]
                    DOC_READS.with(|n| n.set(n.get() + 1));
                    let text = match crate::vfs::read_to_string(&p) {
                        Ok(t) => t,
                        Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
                            let f = crate::not_utf8::record(
                                &id,
                                &rel,
                                p.clone(),
                                md.as_ref(),
                                meta.modified,
                            );
                            self.not_utf8.insert(rel, (stamp, f));
                            self.not_utf8_due = true;
                            continue;
                        }
                        Err(_) => continue,
                    };
                    if self.not_utf8.remove(rel.as_str()).is_some() {
                        self.not_utf8_due = true;
                    }
                    let doc = self.parse_doc(&id, &text).unwrap_or_default();
                    let body = doc.plain_text();
                    let parsed = Parsed {
                        delu_id: delu_md::identity_note_id(&text),
                        fingerprint: delu_annot::text_fingerprint(&text),
                        title: doc.title.text.clone(),
                        icon: doc.icon.clone(),
                        body: body.into(),
                        reminders: doc.reminders(),
                        links: doc.doc_links(),
                        files: self.file_refs(&id, &doc),
                        front: self.front_links(&id, &text),
                    };
                    if let Some((t, len)) = stamp {
                        self.parsed.insert(id.clone(), (t, len), parsed.clone());
                        reparsed = true;
                    }
                    parsed
                }
            };
            let Parsed {
                mut title,
                icon,
                body,
                reminders,
                links,
                ..
            } = parsed;
            if meta.named_by_file() {
                title = self.markdown_title(&id);
            }
            out.push(Entry {
                id,
                meta,
                title,
                icon,
                body,
                reminders,
                links,
                note: None,
                top: String::new(),
            });
        }
        // Folders in id order: the index is a HashMap, whose order changes every time it is re-read.
        let mut folders: Vec<(&String, &Meta)> = self
            .index
            .iter()
            .filter(|(_, m)| m.folder.is_some() && shown(&format!("{}/", m.rel)))
            .collect();
        folders.sort_by(|a, b| a.0.cmp(b.0));
        for (id, meta) in folders {
            let p = self.abs(&meta.rel);
            if let Some(f) = crate::vfs::metadata(&p)
                .ok()
                .and_then(|md| crate::file_ids::look(self.inodes.get(id), &meta.rel, &p, &md))
            {
                inodes.insert(id.clone(), f);
            }
            let title = meta.folder.clone().unwrap_or_default();
            out.push(Entry {
                id: id.clone(),
                meta: meta.clone(),
                title,
                icon: None,
                body: Default::default(),
                reminders: vec![],
                links: vec![],
                note: None,
                top: String::new(),
            });
        }
        if inodes != self.inodes {
            self.inodes = inodes;
            self.inodes_due.set(true);
        }
        self.save_inodes();
        subdocs::mark_notes(&self.folder_notes(), &mut out);
        let seen: HashSet<&str> = out.iter().map(|e| e.id.as_str()).collect();
        self.parsed.keep(|id| seen.contains(id));
        // A refusal never outlives the file at its path (a 本机文件 is not under `keys`).
        let left = self.not_utf8.len();
        self.not_utf8
            .retain(|rel, (_, f)| keys.contains(rel) || f.path.fs_exists());
        if self.not_utf8.len() != left {
            self.not_utf8_due = true;
        }
        self.rebuild_not_utf8();
        // Files that went only leave stale paths behind, which the next launch skips.
        if reparsed {
            let _ = self.save_parsed();
        }
        // Not written (no lock): still seen here, the next `list` writes it.
        let mut wrote_gone = false;
        if (dirty || added) && _lock.is_some() {
            let _ = self.save_index();
            wrote_gone = !gone.is_empty() && self.write_gone(&gone).is_ok();
        }
        if self.v6 {
            self.saw(
                &disk,
                &keys,
                &found.pending,
                found.partial,
                &gone,
                wrote_gone,
            );
        }
        // Entries for files not here are left out of memory but not of the
        // disk: memory and the disk still agree but for them (`Synced::absent`),
        // so the next write reads nothing again until one of their files
        // arrives (and then keeps what its device set) or a device file changes.
        // Written just above (`save_index` marked memory as the disk); unwritten, read next time.
        if disk_left_out
            && _lock.is_some()
            && let Some(s) = self.synced.get_mut()
        {
            s.absent.extend(left_out);
        }
        if self.clean_due == Some(false) {
            self.clean_due = Some(true);
        }
        out
    }

    /// Takes over what `from` (a `tree_writer` of this library that listed it
    /// off the main thread) read: the index as merged, the 回收站 and what each
    /// document's file holds. Safe whatever was written meanwhile: whether
    /// the next write reads the device files again is decided from the disk.
    ///
    /// True when an open page's entry was put back: what `from` listed names it wrongly, so a
    /// `list` is due.
    pub fn adopt(&mut self, mut from: Store) -> bool {
        use std::mem::{replace, take};
        // What is replaced is freed off this thread (`drop_later`); the writer, emptied, here
        // (its `Drop` writes what it kept of the views).
        let old = (
            replace(&mut self.index, take(&mut from.index)),
            replace(&mut self.foreign, take(&mut from.foreign)),
            replace(&mut self.trash, take(&mut from.trash)),
        );
        let spare = self.parsed.adopt(&mut from.parsed);
        self.checked.extend(from.checked.drain());
        // The writer walked the whole library: its refusals are the library's.
        self.not_utf8 = std::mem::take(&mut from.not_utf8);
        self.not_utf8_due = true;
        self.rebuild_not_utf8();
        self.inodes.extend(std::mem::take(&mut from.inodes));
        from.inodes_due.set(false);
        self.inodes_due.set(true);
        self.found.get_mut().extend(from.found.take());
        let mut old_meta = (
            replace(&mut self.seen, take(&mut from.seen)),
            replace(&mut self.merged, take(&mut from.merged)),
            replace(&mut self.synced, take(&mut from.synced)),
            replace(&mut self.seen_trash, take(&mut from.seen_trash)),
            replace(&mut self.here, take(&mut from.here)),
        );
        // A copy for saving one page (`save_writer`) never read which files were seen: this library keeps its own.
        if from.slim {
            std::mem::swap(&mut self.here, &mut old_meta.4);
        }
        self.clock.set(self.clock.get().max(from.clock.get()));
        self.prune_relinks();
        // `from` knows no open pages. One whose making could not be recorded (a full disk, a held
        // sync folder) it took for a file found anew, under another id, and no save of the open
        // page would find its file again: it keeps its own. One with a record went where it says.
        let unrecorded: HashMap<String, Meta> = self
            .loaded
            .borrow()
            .keys()
            .filter(|id| !self.kept(id))
            .filter_map(|id| Some((id.clone(), old.0.get(id)?.clone())))
            .collect();
        let put_back = self.reclaim_open(unrecorded);
        if put_back {
            *self.synced.get_mut() = None;
        }
        // A writer that began before this one (a listing, another window's move) read an older
        // library: taking it over afterwards would put the old paths back.
        self.writes.set(self.writes.get() + 1);
        crate::drop_later::drop_later((old, old_meta, spare));
        put_back
    }

    /// FORMAT 6: the files `list` found here noted in `meta::Here` (a
    /// placeholder is not one: it never was here), the `gone` ones dropped
    /// once their tombstones are written (kept until then).
    /// Only items with a record: one without is found from its file on
    /// every device, and nothing is written when it goes. A whole scan
    /// also forgets what is no longer listed.
    fn saw(
        &mut self,
        disk: &DiskIndex,
        keys: &HashSet<String>,
        pending: &[String],
        partial: bool,
        gone: &[(String, String)],
        wrote: bool,
    ) {
        let mut changed = false;
        let seen = &mut self.here.seen;
        if wrote {
            for (id, _) in gone {
                changed |= seen.remove(id).is_some();
            }
        }
        let pending: HashSet<&str> = pending.iter().map(String::as_str).collect();
        let merged = self.merged.borrow();
        let mut listed = 0;
        for (k, a) in disk {
            match seen.get(&a.id) {
                Some(p) if p == k => {
                    listed += 1;
                    continue;
                }
                Some(_) => listed += 1,
                None => {}
            }
            if a.id.is_empty()
                || !keys.contains(k)
                || pending.contains(k.as_str())
                || !merged.items.contains_key(&a.id)
            {
                continue;
            }
            if seen.insert(a.id.clone(), k.clone()).is_none() {
                listed += 1;
            }
            changed = true;
        }
        drop(merged);
        if !partial && listed + if wrote { 0 } else { gone.len() } < seen.len() {
            let ids: HashSet<&str> = disk
                .values()
                .map(|a| a.id.as_str())
                .chain(gone.iter().filter(|_| !wrote).map(|g| g.0.as_str()))
                .collect();
            seen.retain(|id, _| ids.contains(id.as_str()));
            changed = true;
        }
        if changed {
            let _ = self.here.save(&self.top_dir, &self.key, &self.me.id);
        }
    }

    /// FORMAT 6: `gone` tombstones for pages deleted outside the app, later
    /// than everything about them, with the path each was at (`revive`).
    /// `path` goes too, at the same stamp, so a device's own older `path`
    /// does not outlive the tombstone in its files.
    fn write_gone(&self, gone: &[(String, String)]) -> Result<()> {
        let at = now();
        let changes = gone
            .iter()
            .flat_map(|(id, from)| {
                [
                    (
                        id.clone(),
                        "gone".to_string(),
                        serde_json::json!({ "at": at, "from": from }),
                    ),
                    (id.clone(), "path".to_string(), serde_json::Value::Null),
                ]
            })
            .collect();
        meta::commit_over(
            &self.top_dir,
            &self.me,
            &self.clock,
            &mut self.merged.borrow_mut(),
            changes,
            &mut vec![],
        )
    }

    /// FORMAT 6: files found with no entry (not in `disk`) where a page
    /// deleted outside the app in the last 30 days was (its `gone`'s `from`):
    /// they are that page back (a git branch switched back, a folder put
    /// back), so it gets its `path` again, later than the tombstone, and with
    /// it its id and all it had (pins, order …). Whether any did; then memory
    /// is read again from the device files.
    fn revive(&mut self, disk: &DiskIndex, keys: &HashSet<String>) -> bool {
        let fresh: Vec<&String> = keys.iter().filter(|k| !disk.contains_key(*k)).collect();
        if fresh.is_empty() {
            return false;
        }
        let from = self
            .merged
            .borrow()
            .gone_from(meta::now_ms().saturating_sub(meta::PURGED_KEPT_MS));
        let changes: Vec<_> = fresh
            .into_iter()
            .filter_map(|k| {
                Some((
                    from.get(k)?.clone(),
                    "path".to_string(),
                    serde_json::Value::String(k.clone()),
                ))
            })
            .collect();
        if changes.is_empty()
            || meta::commit_over(
                &self.top_dir,
                &self.me,
                &self.clock,
                &mut self.merged.borrow_mut(),
                changes,
                &mut vec![],
            )
            .is_err()
        {
            return false;
        }
        let mut warnings = vec![];
        self.load_meta(&mut warnings);
        self.warnings.extend(warnings);
        true
    }

    /// What `list` parsed last launch, for the files still where they were.
    fn load_parsed(&mut self) {
        let Some(c) = crate::vfs::read(parsed_cache_path(&self.top_dir, &self.key))
            .ok()
            .and_then(|b| serde_json::from_slice::<ParsedCache>(&b).ok())
        else {
            return;
        };
        if c.version != parsed_cache_version() {
            return;
        }
        let mut docs = c.docs;
        let ids: Vec<String> = self
            .index
            .iter()
            .filter(|(_, m)| m.folder.is_none())
            .map(|(k, _)| k.clone())
            .collect();
        for id in ids {
            let Some(d) = docs.remove(&self.path(&id)) else {
                continue;
            };
            let reminders = d
                .reminders
                .into_iter()
                .map(
                    |(expire, notify, should_notify, whole_day)| crate::model::InlineReminder {
                        expire,
                        notify,
                        should_notify,
                        whole_day,
                    },
                )
                .collect();
            let links = d
                .links
                .into_iter()
                .map(|(target, block, line)| crate::model::DocLink {
                    target,
                    block,
                    line,
                })
                .collect();
            self.parsed.insert(
                id,
                (d.modified, d.len),
                Parsed {
                    title: d.title,
                    delu_id: d.delu_id,
                    fingerprint: d.fingerprint,
                    icon: d.icon,
                    body: d.body.into(),
                    reminders,
                    links,
                    files: d.files,
                    front: d.front,
                },
            );
        }
    }

    fn save_parsed(&self) -> Result<()> {
        let path = parsed_cache_path(&self.top_dir, &self.key);
        if let Some(dir) = path.parent() {
            crate::vfs::create_dir_all(dir)?;
        }
        // Serialized from what `parsed` holds, borrowed: no note's text is copied on the way (C04-05).
        write_cache(
            &path,
            &serde_json::to_vec(&ParsedCacheRef {
                version: parsed_cache_version(),
                docs: DocsRef(self),
            })?,
        )
    }

    /// `read_doc_text`, a file that is not there reading as empty. Any other failure (not UTF-8,
    /// still in iCloud, unreadable) is an error: read as empty it would pass a changed-on-disk
    /// check and be overwritten with only an empty snapshot kept (C04-01).
    fn read_doc_text_or_empty(&self, id: &str) -> Result<String> {
        match self.read_doc_text(id) {
            Err(e)
                if e.downcast_ref::<std::io::Error>()
                    .is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound) =>
            {
                Ok(String::new())
            }
            r => r,
        }
    }

    fn read_doc_text(&self, id: &str) -> Result<String> {
        let p = self.path(id);
        anyhow::ensure!(!crate::vfs::is_dataless(&p), NOT_DOWNLOADED);
        match crate::vfs::read_to_string(&p) {
            // The bytes are not text this library can read: a different encoding, never decoded.
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
                Err(anyhow::Error::new(crate::not_utf8::NotUtf8))
            }
            Err(e)
                if e.kind() == std::io::ErrorKind::NotFound
                    && layout::placeholder(&p).is_some_and(|ph| ph.fs_exists()) =>
            {
                if let Some(ph) = layout::placeholder(&p) {
                    layout::download(&ph);
                }
                anyhow::bail!(NOT_DOWNLOADED)
            }
            r => Ok(r?),
        }
    }

    /// The file of `id` when it is still only in iCloud (#406): `load` fails
    /// on it at once, and reading it (off the main thread) downloads it.
    pub fn cloud_only(&self, id: &str) -> Option<PathBuf> {
        let p = self.path(id);
        (self.index.contains_key(id) && crate::vfs::is_dataless(&p)).then_some(p)
    }

    pub fn load(&self, id: &str) -> Result<Document> {
        self.parse_doc(id, &self.read_doc_text(id)?)
    }

    /// [`Self::load`] with the file text it was parsed from: one read, so the two agree.
    pub fn load_with_text(&self, id: &str) -> Result<(String, Document)> {
        let text = self.read_doc_text(id)?;
        let doc = self.parse_doc(id, &text)?;
        Ok((text, doc))
    }

    /// Only opening an editor establishes a new save baseline; previews must
    /// not hide external changes from an already open editor.
    pub fn load_for_edit(&self, id: &str, shared: bool) -> Result<Document> {
        let xml = self.read_doc_text(id)?;
        let doc = self.parse_doc(id, &xml)?;
        if !shared {
            self.opened.borrow_mut().insert(id.to_string(), xml.clone());
            self.hold(id, xml);
            self.written.borrow_mut().remove(id);
        }
        Ok(doc)
    }

    /// Accept an external revision (another program, the `delu` CLI, an
    /// agent writing a 画板) only when the caller has a clean editor. Documents
    /// and 画板. An error (a file
    /// caught half written, a 画板 emptied before it is written again) keeps
    /// the baseline: the caller keeps what it shows and tries again later.
    pub fn refresh_external(&self, id: &str) -> Result<Option<Document>> {
        self.refresh_external_if(id, |_| true)
    }

    /// [`Self::refresh_external`], asking `take` first: false answers `None` and leaves the
    /// baseline where it is, so the change waits (the writer is at those words) and a save
    /// meanwhile is still refused, never written over it.
    pub fn refresh_external_if(
        &self,
        id: &str,
        take: impl FnOnce(&Document) -> bool,
    ) -> Result<Option<Document>> {
        let disk = self.read_doc_text(id)?;
        if self
            .loaded
            .borrow()
            .get(id)
            .is_none_or(|base| base == &disk)
        {
            return Ok(None);
        }
        // So does an empty DocxXML file as an empty page (a save never writes one), which a save would then keep (#488).
        anyhow::ensure!(
            self.is_markdown(id) || !disk.trim().is_empty(),
            "The note file is empty; it may still be being written"
        );
        let doc = self.parse_doc(id, &disk)?;
        if !take(&doc) {
            return Ok(None);
        }
        // What the editor showed goes into 版本历史 first: an older copy a sync service put back, a
        // file cut short, would otherwise be all there is (#488). Another program saving as it
        // is typed in (a Markdown editor) adds one every five minutes, as a sitting here does.
        let taken = self.written.borrow_mut().insert(id.into(), false) == Some(false);
        self.opened.borrow_mut().insert(id.into(), disk.clone());
        if let Some(base) = self.hold(id, disk) {
            self.keep_version(id, &base, !taken, true);
        }
        Ok(Some(doc))
    }

    /// The open editor of `id` holds `text`, read from its file: the one baseline its next save is
    /// checked against. What was written here before is no longer the file's newest known text.
    fn hold(&self, id: &str, text: String) -> Option<String> {
        self.gates.forget_written(id);
        self.loaded.borrow_mut().insert(id.to_string(), text)
    }

    /// `id`'s file was just saved through another library (the same file, through a top-level
    /// folder nested with this one, whose editor shows the same document): an editor's baseline
    /// here is `text`, what was saved, so this library's next save of it is no conflict. Not what
    /// the file holds by now, which may be someone else's.
    pub fn follow_saved(&self, id: &str, text: &str) {
        if !self.loaded.borrow().contains_key(id) {
            return;
        }
        self.hold(id, text.to_string());
        self.written.borrow_mut().remove(id);
    }

    /// Release a closed editor's conflict-detection baseline, after its last window saved. What
    /// this library wrote last is kept as a version: whatever later takes its place on disk (a
    /// sync service putting an older copy back, another program) leaves it in 版本历史 (#488).
    pub fn forget_loaded(&self, id: &str) {
        self.relinked.take(id);
        let base = self.loaded.borrow_mut().remove(id);
        self.opened.borrow_mut().remove(id);
        if self.written.borrow_mut().remove(id) == Some(true)
            && let Some(t) = base
        {
            self.keep_version(id, &t, true, true);
        }
    }

    /// `previous`, the text of `id` something other than the user's editing replaces (links
    /// rewritten for a move, a title from the sidebar, a page back from the 回收站, a file
    /// changed outside), as a version first: `force`, whatever the interval; the same text as
    /// the newest adds nothing. Best-effort, as every snapshot. `budget`: the library's history
    /// is put back under its budget now, else by the caller once after many (`versions::fit_budget`).
    pub(crate) fn keep_version(&self, id: &str, previous: &str, force: bool, budget: bool) {
        // As a save keeps them: not a 本机文件's. A note no longer in the index
        // (deleted elsewhere while open, M5) still keeps its versions under its
        // id: discarded edits would otherwise vanish with no copy anywhere.
        if self.index.get(id).is_some_and(Meta::local) {
            return;
        }
        let xml = !self.is_markdown(id)
            && (self.index.contains_key(id)
                || crate::docxml::parse(previous)
                    .is_ok_and(|d| crate::docxml::serialize(&d) == previous));
        let ext = if xml { "xml" } else { "md" };
        let base = self.history_base();
        // M4: a forced keep is a rescue copy (text an outside change, a
        // discard or a rewrite is about to replace, often the only copy):
        // pin it `Overwritten` so later pruning cannot drop it unseen.
        // Interval keeps stay ordinary snapshots.
        if force {
            let _ = crate::versions::snapshot_pinned(
                &base,
                id,
                ext,
                previous.as_bytes(),
                crate::time::now_ms(),
                self.settings().history_limit(),
                crate::versions::PinReason::Overwritten,
            );
        } else {
            let _ = crate::versions::snapshot_unbudgeted(
                &base,
                id,
                ext,
                previous.as_bytes(),
                crate::time::now_ms(),
                self.settings().history_limit(),
                force,
            );
        }
        if budget {
            crate::versions::fit_budget(&base, crate::time::now_ms());
        }
    }

    /// 放弃修改 (保存失败): the edits given up are kept as a version, never written to the file.
    pub fn keep_unsaved(&self, id: &str, doc: &Document) {
        let disk = crate::vfs::read_to_string(self.path(id)).ok();
        // M5: a note no longer in the index (deleted elsewhere while open)
        // has no format on record, so `serialize_doc` would write its
        // discarded edits as DocxXML whatever they were. The editor's
        // loaded baseline still carries the format: Markdown unless the
        // baseline is DocxXML verbatim (the same test `keep_version` uses).
        let markdown = self.is_markdown(id)
            || self.loaded.borrow().get(id).is_some_and(|base| {
                !crate::docxml::parse(base).is_ok_and(|d| crate::docxml::serialize(&d) == *base)
            });
        let text = self.serialize_as(id, doc, disk.as_deref(), markdown).0;
        if disk.as_deref() != Some(text.as_str()) {
            self.keep_version(id, &text, true, true);
        }
    }

    /// L2: if `path` is a note of this library, keeps its current text as a
    /// version first (a Markdown export about to replace it at the picked
    /// path), as a save keeps what it replaces. True when a note matched.
    pub fn snapshot_at(&self, path: &std::path::Path) -> bool {
        let Some(id) = self
            .index
            .iter()
            .find(|(id, _)| same_file_at(&self.path(id), path))
            .map(|(id, _)| id.clone())
        else {
            return false;
        };
        if let Ok(text) = crate::vfs::read_to_string(path) {
            self.keep_version(&id, &text, true, true);
        }
        true
    }

    /// The text `id`'s editor loaded (its save baseline), if one is held. The base
    /// of a three-way merge when a save refuses with [`ChangedOnDisk`] (H1).
    pub fn baseline_text(&self, id: &str) -> Option<String> {
        self.loaded.borrow().get(id).cloned()
    }

    /// `id`'s file as it is on disk now.
    pub fn disk_text(&self, id: &str) -> Result<String> {
        self.read_doc_text(id)
    }

    /// `text` read as `id`'s file would be, without touching the file or the baseline.
    pub fn read_as(&self, id: &str, text: &str) -> Result<Document> {
        self.parse_doc(id, text)
    }

    /// What saving `doc` would write, spliced onto the baseline the editor loaded:
    /// the editor's side of a three-way merge, without another writer's change.
    pub fn editor_text(&self, id: &str, doc: &Document) -> Result<String> {
        let base = self
            .loaded
            .borrow()
            .get(id)
            .cloned()
            .or_else(|| self.read_doc_text(id).ok());
        // A refused serialization is reported as itself on the merge path,
        // not flattened into the candidate text under changed-on-disk
        // wording (review "later").
        let (text, refusal) = self.serialize_doc_checked(id, doc, base.as_deref());
        match refusal {
            Some(why) => Err(anyhow::anyhow!(why)),
            None => Ok(text),
        }
    }

    /// Writes a merged text (H1) in place of the outside change a refused save
    /// found, keeping that change as a version first (as every save does).
    /// Refuses with [`ChangedOnDisk`] when the file moved on since `expected_disk`
    /// was read, so a merge never lands over a third change. The caller keeps the
    /// editor's own text as a version first (`keep_unsaved`), so both sides of
    /// the merge survive in History. Returns the meta and the text now on
    /// disk (the serialized merge, which may differ from `merged`): a later
    /// adopt over this write, Undo above all, must expect those bytes.
    pub fn adopt_merged(
        &mut self,
        id: &str,
        merged: &str,
        expected_disk: &str,
    ) -> Result<(Meta, String)> {
        let _lock = self.begin_write()?;
        let disk = self.read_doc_text(id)?;
        if disk != expected_disk {
            let message = if self.index.get(id).is_some_and(Meta::local) {
                "The file was changed elsewhere; the version on disk was not overwritten. Save a copy or reopen the file"
            } else {
                "Another instance changed this note; the version on disk was not overwritten. Save a copy or reload the version on disk"
            };
            return Err(ChangedOnDisk::new(message).into());
        }
        // F1 (H1 review): keep the text being replaced as a forced version
        // before making it the baseline. Once it is the baseline, the save
        // below reads it as this session's own text and its snapshot is a
        // throttled interval one, skipped within minutes of the last
        // snapshot, so the outside change (or, on Undo, the merge) would
        // exist nowhere. Forced here, it always lands (content-deduplicated
        // against the newest version). The save's own snapshot then adds
        // nothing.
        self.keep_version(id, &disk, true, true);
        let before = self.hold(id, disk.clone());
        let meta = self
            .parse_doc(id, merged)
            .and_then(|doc| self.write_doc_against(id, &doc, Some(disk.clone()), false))
            .inspect_err(|_| {
                // Nothing of the merge was written: the editor does not hold the outside change,
                // and its next save must not write over it.
                if let Some(before) = before
                    && self.loaded.borrow().get(id) == Some(&disk)
                {
                    self.loaded.borrow_mut().insert(id.to_string(), before);
                }
            })?;
        // The text on disk now: the baseline the write left (the serialized
        // merge, which normalizes `merged`, or the disk text when nothing
        // needed writing).
        let written = self.loaded.borrow().get(id).cloned().unwrap_or(disk);
        Ok((meta, written))
    }

    pub fn save(&mut self, id: &str, doc: &Document) -> Result<Meta> {
        let _lock = self.begin_write()?;
        self.save_now(id, doc)
    }

    /// A move rewrote links in `id`'s file (`relocate`: the links to files, `[[…]]` links and embeds)
    /// while an editor held them as they were, and nothing else changed: take the file as the editor's
    /// baseline, and give each link as it was → as it is now, for the editor to follow before it
    /// saves (`Relinks::apply`). Mentions only compare by title: their paths were rewritten too, the
    /// editor holds ids. Also what a save of the editor wrote in its place (`save_editor`).
    pub fn follow_relinks(&self, id: &str) -> Option<Relinks> {
        // A 画板 has no links, and its file's canvas settings aren't in what is compared below.
        if self.kind(id) != DocKind::Doc {
            return None;
        }
        self.prune_relinks();
        let kept = self.relinked.take(id);
        let found = (|| {
            let before = self.loaded.borrow().get(id)?.clone();
            let disk = self.read_doc_text(id).ok().filter(|d| *d != before)?;
            let relinks = Relinks::between(
                &self.parse_doc(id, &before).ok()?,
                &self.parse_doc(id, &disk).ok()?,
            )?;
            self.loaded.borrow_mut().insert(id.to_string(), disk);
            Some(relinks)
        })();
        match (kept, found) {
            (Some(mut kept), Some(found)) => {
                kept.then(found);
                Some(kept)
            }
            (kept, found) => kept.or(found),
        }
    }

    /// `follow_relinks`' links to files, as they were → as they are now.
    pub fn follow_moved_links(&self, id: &str) -> Option<HashMap<String, String>> {
        self.follow_relinks(id).map(|r| r.files)
    }

    /// A live Markdown editor saves against the text it loaded, as every save does: with no text
    /// loaded for `id` the save is refused ([`NotOpened`]).
    ///
    /// Saves of one file go one at a time and in the order their text was taken (`save_order`): one
    /// overtaken by a newer save, written by another window meanwhile, writes nothing and returns
    /// [`Superseded`].
    pub fn save_editor(&mut self, id: &str, doc: &Document) -> Result<Meta> {
        let gate = self.gates.of(id);
        let ticket = match &self.save_job {
            Some(job) if job.id == id => job.ticket,
            _ => gate.issue(),
        };
        let _turn = gate.turn();
        if ticket < gate.written() {
            return Err(Superseded.into());
        }
        // A rewrite of the file (links followed a move) made while this save waited for the library's
        // lock came after its text was taken: it is not written over it.
        let saved = self.save_editor_unqueued(id, doc, &|| ticket < gate.written());
        if saved.is_ok() {
            gate.wrote(ticket);
        }
        saved
    }

    /// The text `id`'s file holds after `save_editor` of `doc`, found without writing anything (no
    /// file, history or index write, no lock): what the save serializes, or the file's own text when the
    /// save leaves the file alone. The error is the refusal a preserving save would hit (it would
    /// rewrite blocks nobody touched). A link rewrite that a move left pending for the editor to
    /// follow is not applied here. Tests of what a save produces read it instead of saving: a save
    /// that writes flushes the note, its history copy and the index to the drive.
    pub fn text_after_save(&self, id: &str, doc: &Document) -> Result<String> {
        let disk = self.read_doc_text(id)?;
        let (xml, _copies, refusal) = self.serialize_with_copies(id, doc, Some(&disk));
        if let Some(why) = refusal {
            anyhow::bail!(why);
        }
        Ok(if self.left_alone(id, &xml, Some(&disk)) {
            disk
        } else {
            xml
        })
    }

    /// Whether a save that serialized `xml` leaves the file, whose text is `disk`, alone: no write, no
    /// new modification time. For Markdown that is the user's formatting to keep: byte-identical, or
    /// the same title keys and a reparse that serializes to the same text. For our own DocxXML the
    /// serializer is deterministic, so byte-identical is the whole test (audit F4). An edited
    /// DocxXML note is still written whole (our format may be) and the tests pin that it reads back
    /// equal. (The `title:` key is Delu's to keep up to date, so a text that differs in it is a
    /// change even when the page reads back as itself.)
    fn left_alone(&self, id: &str, xml: &str, disk: Option<&str>) -> bool {
        disk.is_some_and(|d| d == xml)
            || (self.is_markdown(id)
                && disk.is_some_and(|d| {
                    delu_md::frontmatter_key(d, "title") == delu_md::frontmatter_key(xml, "title")
                        && delu_md::frontmatter_key(d, crate::markdown::DELU_TITLE)
                            == delu_md::frontmatter_key(xml, crate::markdown::DELU_TITLE)
                        && self
                            .parse_doc(id, d)
                            .is_ok_and(|was| self.serialize_doc(id, &was, Some(d)) == xml)
                }))
    }

    /// Whether a background save of `id` (`save_writer`) is on its way: the disk may hold text this
    /// library has not taken over yet (`adopt_saved`).
    pub fn saving(&self, id: &str) -> bool {
        self.gates.flying(id)
    }

    fn save_editor_unqueued(
        &mut self,
        id: &str,
        doc: &Document,
        overtaken: &dyn Fn() -> bool,
    ) -> Result<Meta> {
        if !overtaken()
            && let Some(meta) = self.unchanged_save(id, doc)
        {
            return Ok(meta);
        }
        let _lock = self.begin_write()?;
        if overtaken() {
            return Err(Superseded.into());
        }
        // The check below is against the text the editor opened. Without one it would be skipped, and
        // the file written over whatever it holds.
        if !self.loaded.borrow().contains_key(id) {
            return Err(NotOpened.into());
        }
        if !self.is_markdown(id) {
            return self.save_now(id, doc);
        }
        let disk = self.read_doc_text(id)?;
        // A move rewrote the links of this file while the editor held them as they were: they are
        // saved as the file has them now (and the editor is told, `follow_relinks`), not written back.
        if let Some(relinks) = self.relinks_to_follow(id, &disk) {
            let mut followed = doc.clone();
            relinks.apply(&mut followed);
            self.relinked.set(id, relinks);
            // Where only links differ, or the rewrite was over our own newest text, the file is
            // the baseline now, so the editor's own edits still go through the on-disk check in
            // `write_doc_against`. With anything else in it (a change still waiting for the
            // writer) the baseline stays and the save is refused, for the merge.
            if self.gates.last_written_is(id, &disk) || self.differs_in_links_alone(id, &disk) {
                self.loaded
                    .borrow_mut()
                    .insert(id.to_string(), disk.clone());
            }
            return self.write_doc_against(id, &followed, Some(disk), false);
        }
        // H1: a Markdown editor save checks the disk against the baseline it loaded, as
        // `save` does. A mismatch refuses with `ChangedOnDisk`; the caller merges or
        // reloads rather than writing over the outside change.
        self.write_doc_against(id, doc, Some(disk), false)
    }

    /// A save of one page's copy of the library (`save_writer`) that changes nothing: the text is the one the
    /// file holds, as the editor loaded it, nothing in it is rewritten or renamed, and the file is left alone
    /// (`left_alone`). It is answered from the file and the copy's own entry, without the library's lock and
    /// without taking in the device files again (`begin_write`): that read every shard of a library, about
    /// five milliseconds in a hundred and fifty notes, on every autosave of an untouched note. The same
    /// result as the write path's: the entry's modified time and table widths, and the copy's note that the
    /// page is no longer written by this session. `None` for any other save, which takes the write path.
    fn unchanged_save(&mut self, id: &str, doc: &Document) -> Option<Meta> {
        if !self.slim || self.batch.lock.is_some() || !self.is_markdown(id) {
            return None;
        }
        let disk = self.read_doc_text(id).ok()?;
        if self.loaded.borrow().get(id) != Some(&disk)
            || self.relinks_to_follow(id, &disk).is_some()
        {
            return None;
        }
        let (xml, copies, refusal) = self.serialize_with_copies(id, doc, Some(&disk));
        if refusal.is_some() || !copies.is_empty() || !self.left_alone(id, &xml, Some(&disk)) {
            return None;
        }
        // A title that asks for another file name is a rename, which only the write path follows.
        if !self.named_by_file(id) || doc.title.text.trim() != self.markdown_title(id) {
            return None;
        }
        let widths = crate::markdown::table_widths(&doc.blocks);
        let m = self.index.get_mut(id)?;
        m.modified = now();
        m.table_widths = widths;
        let m = m.clone();
        self.written.borrow_mut().remove(id);
        Some(m)
    }

    /// What a rewrite of `id`'s file (a move, `relocate`) changed that its editor has yet to follow: what the
    /// rewrite noted when it wrote (it cannot be told from an edit by the text: a background save may
    /// have written more since), and what the text shows, `disk` against the baseline the editor loaded.
    fn relinks_to_follow(&self, id: &str, disk: &str) -> Option<Relinks> {
        let kept = self.relinked.get(id);
        let found = self.relinked_since_load(id, disk);
        match (kept, found) {
            (Some(mut kept), Some(found)) => {
                kept.then(found);
                Some(kept)
            }
            (kept, found) => kept.or(found),
        }
    }

    /// Runs `f`, a gesture that takes the library's write lock itself, and then follows what it moved in
    /// the links of the notes that mention it, a note at a time (`relink_files`). Moving the files and
    /// the index is one write under one lock; rewriting the notes that link to them is as many writes as
    /// there are notes, each under a lock of its own, so a save of another note, a switch or a quit does not
    /// wait for all of them (a note with two thousand backlinks held the lock for many seconds).
    /// Inside a batch, whose lock is held until its end, they follow at once.
    pub(crate) fn deferred<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        if self.deferring || self.batch.depth > 0 {
            return f(self);
        }
        // Before the library's lock (`f` takes it): an earlier move still writing its links is waited for.
        let sequence = self.relink_turn.clone();
        let _turn = sequence.turn();
        self.deferring = true;
        let out = f(self);
        self.deferring = false;
        if let Some(job) = self.rewrites.take() {
            self.relink_files(job, false);
        }
        out
    }

    /// Only the files an editor holds keep what a move rewrote in them.
    fn prune_relinks(&self) {
        let loaded = self.loaded.borrow();
        self.relinked.keep_only(|id| loaded.contains_key(id));
    }

    fn differs_in_links_alone(&self, id: &str, disk: &str) -> bool {
        let Some(before) = self.loaded.borrow().get(id).cloned() else {
            return false;
        };
        match (self.parse_doc(id, &before), self.parse_doc(id, disk)) {
            (Ok(before), Ok(disk)) => Relinks::between(&before, &disk).is_some(),
            _ => false,
        }
    }

    /// The links a rewrite of `id`'s file (a move, `relocate`) changed since the editor loaded it:
    /// `disk` against the text it holds, when that is all that differs.
    fn relinked_since_load(&self, id: &str, disk: &str) -> Option<Relinks> {
        let before = self.loaded.borrow().get(id)?.clone();
        if before == disk {
            return None;
        }
        let relinks = Relinks::between(
            &self.parse_doc(id, &before).ok()?,
            &self.parse_doc(id, disk).ok()?,
        )?;
        (!relinks.is_empty()).then_some(relinks)
    }

    /// `save_editor` for the window's thread: the text is written, but a file
    /// name the new title asks for is left to `follow_name` (true then).
    /// Renaming the file rewrites every link to it, and under a 正文 moves
    /// the whole folder: seconds for a big one. Until it has followed, the
    /// document is where it was, under its old name.
    pub fn save_editor_naming_later(&mut self, id: &str, doc: &Document) -> Result<(Meta, bool)> {
        self.name_later.set(Some(false));
        let r = self.save_editor(id, doc);
        let due = self.name_later.take().unwrap_or(false);
        r.map(|m| (m, due))
    }

    /// The editor's save: `was` is the title the note had when the person started on it, `typing`
    /// whether they are still in the title (CONSTITUTION Article 7).
    ///
    /// A file is renamed once, when they are done with the title: never while `typing`, never for an
    /// empty title, and never for a title they did not change, so a rename made outside the app
    /// stands. True when the rename is owed to [`Self::follow_name`]. A file's name is where its
    /// title is kept, so until the rename the typed letters are kept beside the library
    /// ([`Self::title_draft`]).
    pub fn save_editor_titled(
        &mut self,
        id: &str,
        doc: &Document,
        was: &str,
        typing: bool,
    ) -> Result<(Meta, bool)> {
        let typed = doc.title.text.trim();
        let changed = !typed.is_empty() && typed != was.trim();
        // A title that is nowhere but in the file's name; any other is written in the file.
        let by_name =
            !self.flat && (self.named_by_file(id) || self.index.get(id).is_some_and(Meta::local));
        if changed && !typing {
            // Before the write: the app may be ended between it and the rename.
            if by_name {
                self.keep_title_draft(id, typed);
            }
            let (meta, name_due) = self.save_editor_naming_later(id, doc)?;
            if !name_due {
                self.drop_title_draft(id);
            }
            return Ok((meta, name_due));
        }
        if by_name && changed {
            self.keep_title_draft(id, typed);
        } else {
            self.drop_title_draft(id);
        }
        // Saved under the title the file has, so nothing moves and no front matter is written.
        if by_name && !typed.is_empty() && typed != self.markdown_title(id) {
            let mut kept = doc.clone();
            kept.title = crate::model::RichText::plain(
                self.file_title(id)
                    .unwrap_or_else(|_| self.markdown_title(id)),
            );
            return Ok((self.save_editor_naming_later(id, &kept)?.0, false));
        }
        Ok((self.save_editor_naming_later(id, doc)?.0, false))
    }

    /// The title `id`'s file has now: for Markdown its name, or the whole title in its front matter
    /// when the name cannot say it.
    pub fn file_title(&self, id: &str) -> Result<String> {
        if !self.is_markdown(id) {
            return Ok(self.load(id)?.title.text.trim().to_string());
        }
        let text = self.read_doc_text(id)?;
        let layout = delu_md::locate(&text);
        Ok(crate::markdown::full_title(
            crate::markdown::front_matter_without_bom(&layout),
            &self.markdown_title(id),
        ))
    }

    /// The letters of a title the file is not named after yet: left by a save made while it was
    /// being typed, for an app ended before the rename.
    pub fn title_draft(&self, id: &str) -> Option<String> {
        crate::vfs::read_to_string(self.title_draft_file(id)?)
            .ok()
            .filter(|t| !t.trim().is_empty())
    }

    /// This computer's alone, like `files.json`: one small file per note.
    fn title_draft_file(&self, id: &str) -> Option<PathBuf> {
        (!self.flat && safe_entry_id(id)).then(|| {
            self.internal()
                .join("local")
                .join(&self.me.id)
                .join("titles")
                .join(id)
        })
    }

    fn keep_title_draft(&mut self, id: &str, title: &str) {
        // A library whose folder is gone is never made anew by this.
        let Some(file) = self
            .title_draft_file(id)
            .filter(|_| self.top_dir.fs_is_dir())
        else {
            return;
        };
        let written = file
            .parent()
            .map_or(Ok(()), crate::vfs::create_dir_all)
            .map_err(anyhow::Error::from)
            .and_then(|()| write_atomic(&file, title.as_bytes()));
        if let Err(e) = written {
            self.warnings
                .push(format!("Could not keep the title being typed: {e}"));
        }
    }

    fn drop_title_draft(&self, id: &str) {
        if let Some(file) = self.title_draft_file(id) {
            // Nearly always there is none.
            let _ = crate::vfs::remove_file(file);
        }
    }

    /// What `save_editor_naming_later` left: `id`'s file (under a 正文, its
    /// folder) takes the name of its title, links following. A document's
    /// title is read from its file, so a save since is never undone; `title`
    /// is for a Markdown file or 画板, whose title is only its name.
    pub fn follow_name(&mut self, id: &str, title: &str) -> Result<()> {
        self.deferred(|s| s.follow_name_locked(id, title))
    }

    fn follow_name_locked(&mut self, id: &str, title: &str) -> Result<()> {
        let _lock = self.begin_write()?;
        anyhow::ensure!(self.index.contains_key(id), "Note not found");
        let title = if self.named_by_file(id) {
            title.trim().to_string()
        } else {
            self.load(id)?.title.text.trim().to_string()
        };
        if title.is_empty() {
            return Ok(());
        }
        self.follow_title(id, &title, true)?;
        // Followed: unless more has been typed since, nothing is left to keep.
        if self.title_draft(id).is_some_and(|d| d.trim() == title) {
            self.drop_title_draft(id);
        }
        Ok(())
    }

    /// Whether `follow_title` would move something in the library for this
    /// title. A 本机文件 is renamed beside itself and the old layout only
    /// notes the name: neither is worth putting off.
    fn title_moves(&self, id: &str, title: &str, renamed: bool) -> bool {
        let Some(m) = self
            .index
            .get(id)
            .filter(|m| m.path.is_none() && !self.flat && !title.trim().is_empty())
        else {
            return false;
        };
        let base = file_name_for(title);
        // As `follow_title`: a name numbered because it was taken is looked at again only on a rename.
        let moves = |stem: &str| {
            if layout::name_fits(stem, &base) {
                renamed && stem != base
            } else {
                true
            }
        };
        let stem = stem_of(base_name(&m.rel));
        match self.folder_of_note(id) {
            Some(f) => moves(base_name(&self.index[&f].rel)) || !layout::name_fits(stem, &base),
            None => moves(stem),
        }
    }

    /// `save` for callers that already hold the write lock. A new id becomes a
    /// DocxXML file at the top of the library, named after its title.
    fn save_now(&mut self, id: &str, doc: &Document) -> Result<Meta> {
        self.save_in(id, doc, None)
    }

    /// `save_now`, a new id going into folder `parent`.
    fn save_in(&mut self, id: &str, doc: &Document, parent: Option<&str>) -> Result<Meta> {
        let new = !self.index.contains_key(id);
        if new {
            let t = now();
            let dir = self.folder_rel(parent);
            let rel = if self.flat {
                String::new()
            } else {
                join_rel(
                    &dir,
                    &self.free_name(&dir, &file_name_for(&doc.title.text), Some("xml"), None),
                )
            };
            self.index.insert(
                id.to_string(),
                Meta {
                    created: t,
                    modified: t,
                    rel,
                    ..Default::default()
                },
            );
            if !dir.is_empty() {
                derive_tree(&mut self.index);
            }
        }
        let r = self.write_doc(id, doc);
        if r.is_err() && new {
            self.index.remove(id);
        }
        r
    }

    fn write_doc(&mut self, id: &str, doc: &Document) -> Result<Meta> {
        // Read without an editor's baseline too (a page renamed from the sidebar, the CLI): what it replaces is kept as a version.
        let disk = crate::vfs::read_to_string(self.path(id)).ok();
        self.write_doc_against(id, doc, disk, false)
    }

    fn write_doc_against(
        &mut self,
        id: &str,
        doc: &Document,
        disk: Option<String>,
        overwrite: bool,
    ) -> Result<Meta> {
        // A document's title is in its file: it is a rename when it differs from the one `list` read, asked
        // before this write changes the file the listing is kept by.
        let retitled = self
            .parsed_as_on_disk(id)
            .is_some_and(|p| p.title != doc.title.text.trim());
        let (xml, copies, refusal) = self.serialize_with_copies(id, doc, disk.as_deref());
        // Audit F2: never write a form that rewrites untouched blocks. The
        // editor keeps the words; the file stays as it was.
        if let Some(why) = refusal {
            anyhow::bail!(why);
        }
        if !overwrite && let Some(previous) = self.loaded.borrow().get(id) {
            let disk = disk.as_deref().ok_or_else(|| {
                anyhow::anyhow!(
                    "The note's file is no longer where it was; it may have been moved or deleted"
                )
            })?;
            let message = if self.index.get(id).is_some_and(Meta::local) {
                "The file was changed elsewhere; the version on disk was not overwritten. Save a copy or reopen the file"
            } else {
                "Another instance changed this note; the version on disk was not overwritten. Save a copy or reload the version on disk"
            };
            // F3 (H1 review): text this library's own gated writers put on
            // disk (a background save `adopt_saved` has not landed as the
            // baseline yet) is our own change, not an outside one. The gate
            // holds it verbatim, and only until the editor takes in another
            // text (`hold`): matching bytes are ours until then.
            if disk != previous.as_str() && disk != xml && !self.gates.last_written_is(id, disk) {
                return Err(ChangedOnDisk::new(message).into());
            }
        }
        // A file whose content did not change is left alone (`left_alone`).
        let same = self.left_alone(id, &xml, disk.as_deref());
        if !same {
            // Images and attachments first, so the file never links to a missing one
            // (beside a 本机文件, or in an Obsidian vault's attachment folder).
            if let Some(base) = self.base(id).or_else(|| {
                (!copies.is_empty())
                    .then(|| self.path(id).parent().map(Path::to_path_buf))
                    .flatten()
            }) {
                for (src, rel) in &copies {
                    let to = crate::paths::resolve(rel, &base);
                    if !to.fs_exists() {
                        if let Some(dir) = to.parent() {
                            crate::vfs::create_dir_all(dir)?;
                        }
                        copy_synced(src, &to)?;
                    }
                    self.copied
                        .borrow_mut()
                        .entry(id.to_string())
                        .or_default()
                        .insert(src.clone(), rel.clone());
                }
            }
            self.write_file_expected(
                &self.path(id),
                xml.as_bytes(),
                disk.as_deref().map(str::as_bytes),
            )?;
            // F3: the gate remembers this verbatim text, so a sibling save
            // that reads it from disk before `adopt_saved` lands it as this
            // library's baseline does not read it as an outside change.
            self.gates.note_written(id, xml.clone());
            if self.is_markdown(id) {
                // what this save put in the `title:` key is Delu's until the rename has followed
                let key = |t: &str| match delu_md::frontmatter_key(t, "title") {
                    delu_md::KeyValue::Scalar(v) => Some(v.trim().to_string()),
                    _ => None,
                };
                match (key(&xml), disk.as_deref().and_then(key)) {
                    (Some(v), was) if was.as_ref() != Some(&v) => {
                        self.titled.borrow_mut().insert(id.to_string(), v);
                    }
                    (None, _) => {
                        self.titled.borrow_mut().remove(id);
                    }
                    _ => {}
                }
            }
            // The previous text is already in `disk`: a snapshot costs no
            // extra read. History is best-effort — it never fails the save.
            if let Some(previous) = disk.as_deref()
                && previous != xml.as_str()
                && !self.index.get(id).is_some_and(Meta::local)
            {
                let ext = if self.is_markdown(id) { "md" } else { "xml" };
                let limit = self.settings().history_limit();
                // The interval only spaces this library's own saves of an editing session: a text it
                // read (opened, written by another device or program) is always kept (#488).
                let ours = self.written.borrow().get(id) == Some(&true)
                    && self.loaded.borrow().get(id).is_some_and(|l| l == previous);
                // M4: a text this session did not write (an outside change this
                // save replaces, merged or not) is pinned `Overwritten`: it may
                // be the only copy, and later saves must not prune it unseen.
                // F1 note: adopt_merged keeps its text forced before the write,
                // so this branch's snapshot of the same bytes deduplicates.
                if ours {
                    if let Err(e) = crate::versions::snapshot(
                        &self.history_base(),
                        id,
                        ext,
                        previous,
                        crate::time::now_ms(),
                        limit,
                        !ours,
                    ) {
                        self.warnings
                            .push(format!("Could not save version history: {e}"));
                    }
                } else {
                    match crate::versions::snapshot_pinned(
                        &self.history_base(),
                        id,
                        ext,
                        previous.as_bytes(),
                        crate::time::now_ms(),
                        limit,
                        crate::versions::PinReason::Overwritten,
                    ) {
                        Ok(crate::versions::SnapshotOutcome::Written) => {
                            crate::versions::fit_budget(
                                &self.history_base(),
                                crate::time::now_ms(),
                            );
                        }
                        Ok(_) => {}
                        Err(e) => {
                            self.warnings
                                .push(format!("Could not save version history: {e}"));
                        }
                    }
                }
            }
        }
        let title = doc.title.text.trim().to_string();
        let named = self.named_by_file(id);
        let changed = if named {
            title != self.markdown_title(id)
        } else {
            true
        };
        let renamed = named || retitled;
        if changed && !(named && title.is_empty()) {
            // The window's save leaves the move to `follow_name`, off its thread.
            if self.name_later.get().is_some() && self.title_moves(id, &title, renamed) {
                self.name_later.set(Some(true));
            } else if let Err(e) = self.follow_title(id, &title, renamed) {
                self.warnings
                    .push(format!("Could not rename the file to match the title: {e}"));
            }
        }
        let t = now();
        let widths = self
            .is_markdown(id)
            .then(|| crate::markdown::table_widths(&doc.blocks));
        let m = self
            .index
            .get_mut(id)
            .ok_or_else(|| anyhow::anyhow!("Note not found"))?;
        m.modified = t;
        // A column resized in a Markdown file leaves its text as it was: the widths go here.
        if let Some(w) = widths {
            m.table_widths = w;
        }
        let m = m.clone();
        // What `list` read of it is stale (a link added, for `relocate`); it reads it again anyway.
        if !same {
            let names = (self.file_refs(id, doc), self.front_links(id, &xml));
            self.parsed.written(id, names);
            self.note_file(id);
        }
        // The file is written: it is the baseline now, before the index (which can fail on its own,
        // a full disk, a held sync file) is, or every later save would refuse as changed (C04-02).
        self.loaded
            .borrow_mut()
            .insert(id.to_string(), if same { disk.unwrap_or(xml) } else { xml });
        if same {
            self.written.borrow_mut().remove(id);
        } else {
            self.written.borrow_mut().insert(id.to_string(), true);
        }
        self.save_index()?;
        Ok(m)
    }

    pub fn create(&mut self) -> Result<(String, Document)> {
        let doc = Document::default();
        let id = self.create_from(&doc)?;
        Ok((id, doc))
    }

    /// Save `doc` as a new document (创建副本, import).
    pub fn create_from(&mut self, doc: &Document) -> Result<String> {
        self.create_from_in(doc, None)
    }

    /// `create_from` into folder `parent` (`None`: the top), as its last
    /// child; the file is written there, never moved there afterwards.
    pub fn create_from_in(&mut self, doc: &Document, parent: Option<&str>) -> Result<String> {
        let id = uuid::Uuid::new_v4().to_string();
        let lock = self.begin_write()?;
        self.validate_folder(None, parent)?;
        self.save_in(&id, doc, parent)?;
        self.record_file_change(&id, None);
        // `move_in_tree` takes the lock itself: outside a batch, holding it here would wait on ourselves.
        drop(lock);
        self.place_new(&id, parent)?;
        Ok(id)
    }

    /// A new Markdown document in the library (导入, 创建副本): `doc`
    /// named after its title, saved as a normal save saves it. `source` is
    /// the text it was read from (front matter, then body; "" for a note
    /// made new): what `doc` still says as `source` does stays as it is,
    /// byte for byte, so an import keeps the writer's bullets, numbering,
    /// spacing, line endings, byte order mark and front matter.
    pub fn create_markdown(&mut self, doc: &Document, source: &str) -> Result<String> {
        self.create_markdown_in(doc, source, None)
    }

    /// `create_markdown` into folder `parent`, like `create_from_in`.
    pub fn create_markdown_in(
        &mut self,
        doc: &Document,
        source: &str,
        parent: Option<&str>,
    ) -> Result<String> {
        let id = uuid::Uuid::new_v4().to_string();
        let lock = self.begin_write()?;
        self.validate_folder(None, parent)?;
        let t = now();
        if self.flat {
            self.require_markdown_format()?;
            self.index.insert(
                id.clone(),
                Meta {
                    created: t,
                    modified: t,
                    markdown: true,
                    name: Some(doc.title.text.trim().to_string()),
                    ..Default::default()
                },
            );
        } else {
            let dir = self.folder_rel(parent);
            let rel = join_rel(
                &dir,
                &self.free_name(&dir, &file_name_for(&doc.title.text), Some("md"), None),
            );
            self.index.insert(
                id.clone(),
                Meta {
                    created: t,
                    modified: t,
                    rel,
                    ..Default::default()
                },
            );
            derive_tree(&mut self.index);
        }
        // The one way a note is saved (`serialize_as`), over the text it came from: its
        // pictures relative to its folder, the title kept in the front matter where the file
        // name cannot hold it, and the blocks that still read as they did left as written.
        let original = (!source.is_empty()).then_some(source);
        let (mut text, _, refusal) = self.serialize_as(&id, doc, original, true);
        if refusal.is_some() {
            // No form that keeps the source's lines reads back as this document (a picture's new
            // address changed what a neighbour means): the note is written fresh, as a new one is.
            text = self.serialize_as(&id, doc, None, true).0;
        }
        // A free name was looked for above; a file that came to it since stays as it is.
        let path = self.path(&id);
        if let Err(e) = self.write_file_expected(&path, text.as_bytes(), None) {
            // It can fail with the file in place: written, but its folder not flushed.
            let made = !e.is::<ChangedOnDisk>()
                && crate::vfs::read(&path).is_ok_and(|now| now == text.as_bytes());
            if !made {
                self.index.remove(&id);
                return Err(e);
            }
        }
        // The file is there, so the note is made, whatever fails from here: a caller told that
        // it is not would make another. What it says is its baseline, by which its row is kept
        // (`reclaim_open`) until a save writes the index, or says that it cannot.
        let recorded = self.save_index();
        self.record_file_change(&id, None);
        drop(lock);
        if let Err(e) = recorded.and_then(|()| self.place_new(&id, parent)) {
            self.loaded.borrow_mut().insert(id.clone(), text);
            self.warnings
                .push(format!("Could not record a new note: {e:#}"));
        }
        Ok(id)
    }

    /// `doc`, a copy of a note, saved as a new one in folder `parent`: Markdown, which Delu
    /// reads, unless it comes from an old-format note (not `from_markdown`) and Markdown
    /// would drop some of it ([`crate::markdown::losses`]): then in the old format.
    pub fn create_copy(
        &mut self,
        doc: &Document,
        from_markdown: bool,
        parent: Option<&str>,
    ) -> Result<String> {
        if from_markdown || crate::markdown::losses(doc).is_empty() {
            self.create_markdown_in(doc, "", parent)
        } else {
            self.create_from_in(doc, parent)
        }
    }

    /// The relative path of folder `parent` ("" for the top or the old layout).
    fn folder_rel(&self, parent: Option<&str>) -> String {
        if self.flat {
            return String::new();
        }
        parent
            .and_then(|p| self.index.get(p))
            .map(|m| m.rel.clone())
            .unwrap_or_default()
    }

    /// A document just made in folder `parent` becomes its last child, as
    /// 移动到 would put it (the old layout records the folder only here).
    fn place_new(&mut self, id: &str, parent: Option<&str>) -> Result<()> {
        // 自动排序 must not rewrite the hand order: the page stays unplaced,
        // and 手动排序 shows it at the top.
        if parent.is_some() {
            self.move_in_tree_with(id, parent, None, self.place_by_hand)?;
        }
        Ok(())
    }

    /// A Markdown document's front matter, as on disk.
    pub fn front_matter_of(&self, id: &str) -> String {
        if !self.is_markdown(id) {
            return String::new();
        }
        let text = crate::vfs::read_to_string(self.path(id)).unwrap_or_default();
        // One parser decides where the envelope is: a second U+FEFF is body text, so a
        // double-BOM note has no front matter.
        let layout = delu_md::locate(&text);
        crate::markdown::front_matter_without_bom(&layout).to_string()
    }

    /// Whether Markdown note `id`'s file holds front matter a person wrote (more than Delupad's
    /// own keys).
    pub fn has_front_matter(&self, id: &str) -> bool {
        let front = self.front_matter_of(id).replace("\r\n", "\n");
        !["delu-id", "delu-title"]
            .iter()
            .fold(front, |f, key| delu_md::frontmatter_remove(&f, key))
            .trim()
            .is_empty()
    }

    /// Whether the 回收站 holds a Markdown file whose note id is `note`. Links are not followed.
    pub fn note_in_trash(&self, note: &str) -> bool {
        fn holds(page: &Path, note: &str) -> bool {
            let Ok(kind) = page.fs_symlink_metadata() else {
                return false;
            };
            if kind.is_dir() {
                crate::vfs::read_dir(page)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .any(|e| holds(&e.path(), note))
            } else {
                kind.is_file() && note_id_in(page).as_deref() == Some(note)
            }
        }
        holds(&self.internal().join("trash"), note)
    }

    /// Sets (or, with `None`, removes) a Markdown note's `delu-id:` — the
    /// reader's durable note identity, the only frontmatter key that is
    /// ours — touching nothing else in the
    /// file. The editor's loaded baseline follows, so its next save
    /// neither refuses over the change nor drops the line (saves preserve
    /// the frontmatter on disk). No version snapshot: this is metadata,
    /// not an edit to the author's text. `true` when the file changed.
    /// A note that is not a library Markdown file is left alone (`false`).
    pub fn set_note_id(&mut self, id: &str, note_id: Option<&str>) -> Result<bool> {
        let _lock = self.begin_write()?;
        let Some(m) = self.index.get(id) else {
            return Ok(false);
        };
        if !m.markdown || m.local() || m.attachment() {
            return Ok(false);
        }
        let path = self.path(id);
        // Left alone: a symlink (the atomic write would replace the link
        // with a regular file), a read-only file (the write would bypass
        // the author's intent), and anything whose `delu-id:` appears
        // twice (frontmatter_set/remove touch only the first).
        let link_meta = path.as_path().fs_symlink_metadata();
        if link_meta
            .as_ref()
            .is_ok_and(|mm| mm.file_type().is_symlink())
        {
            return Ok(false);
        }
        if link_meta
            .as_ref()
            .is_ok_and(|mm| mm.permissions().readonly())
        {
            return Ok(false);
        }
        let text = crate::vfs::read_to_string(&path)?;
        let held = self.editor_holds(id, &text);
        // Frontmatter that does not parse (an unclosed fence) is left
        // alone, byte for byte: no second block is prepended above it.
        if delu_md::frontmatter_broken(&text) {
            return Ok(false);
        }
        if delu_md::frontmatter_key_count(&text, "delu-id") > 1 {
            return Ok(false);
        }
        // Ours is `delu-id:` only. A person's own `id:` — any shape,
        // block-scalar and list values included — is never read here.
        let new = match note_id {
            Some(v) => delu_md::frontmatter_set(&text, "delu-id", v),
            None => delu_md::frontmatter_remove(&text, "delu-id"),
        };
        if new == text {
            return Ok(false);
        }
        // Changed under us (an outside edit between the read and the
        // write): leave it; the next repair pass splices again.
        if crate::vfs::read_to_string(&path)? != text {
            return Ok(false);
        }
        // The time the file had before the splice, to put back after:
        // the added/removed line alone must not make the note look
        // edited (lists order by it). Captured at the read above.
        let was_secs = link_meta
            .as_ref()
            .ok()
            .and_then(|mm| mm.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs());
        self.write_file(&path, new.as_bytes())?;
        // Nobody else wrote in between (the text is still exactly what
        // the splice wrote): put the file's time back.
        if was_secs > 0 && crate::vfs::read_to_string(&path).is_ok_and(|t| t == new) {
            let _ = crate::vfs::set_modified(&path, was_secs);
        }
        // Taken as the editor's own only over what it holds: a change still waiting for the writer
        // is in this text too, and the next save has to find it.
        if held {
            if self.loaded.borrow().get(id) == Some(&text) {
                self.loaded.borrow_mut().insert(id.to_string(), new.clone());
            }
            self.gates.note_written(id, new);
        }
        self.parsed.stale(id);
        Ok(true)
    }

    /// Whether `id`'s open editor holds `text`: the text it loaded, or one written through the
    /// file's gate that is yet to be taken as loaded (a background save). A write of ours beside
    /// the editor (the id line, links after a move) is the editor's own only over such a text.
    fn editor_holds(&self, id: &str, text: &str) -> bool {
        self.loaded.borrow().get(id).is_some_and(|l| l == text)
            || self.gates.last_written_is(id, text)
    }

    /// The remembered stamp of a file this store last wrote (see
    /// `written_stamp_matches`).
    fn record_written(&self, path: &Path) {
        if let Ok(m) = crate::vfs::metadata(path)
            && let Ok(t) = m.modified()
        {
            self.written_stamp
                .borrow_mut()
                .insert(path.to_path_buf(), (t, m.len()));
        }
    }

    /// True when the file's current stamp is the one this store itself
    /// last wrote: our own save, as opposed to an outside change. One
    /// metadata look-up, no file read. False when we never wrote it or
    /// it changed under us.
    pub fn written_stamp_matches(&self, id: &str) -> bool {
        let path = self.path(id);
        let Some(want) = self.written_stamp.borrow().get(&path).cloned() else {
            return false;
        };
        crate::vfs::metadata(&path)
            .is_ok_and(|m| m.modified().is_ok_and(|t| t == want.0) && m.len() == want.1)
    }

    /// Whether `id`'s file may carry the note id `note`, by what `list` last read and with no
    /// look at the disk: false only when that reading had another id or none. It picks
    /// candidates out of a large library; [`Self::cached_note_id`] or the file itself says.
    pub fn may_carry_note_id(&self, id: &str, note: &str) -> bool {
        self.parsed
            .listed(id)
            .is_none_or(|p| p.delu_id.as_deref() == Some(note))
    }

    /// Every note `list` has read, with the note id its file had then (`None`: no id line), with no
    /// look at the disk. A note missing here has not been read.
    pub fn listed_note_ids(&self) -> impl Iterator<Item = (&str, Option<&str>)> {
        self.parsed.iter().map(|(id, p)| (id, p.delu_id.as_deref()))
    }

    /// The note's `delu-id:` from the parsed cache: `None` (outer) when
    /// the note was not parsed yet (its identity is unknown without a
    /// read), otherwise its id as the index holds it.
    pub fn cached_note_id(&self, id: &str) -> Option<Option<String>> {
        self.parsed_as_on_disk(id).map(|p| p.delu_id.clone())
    }

    /// Where a 本机文件 is.
    pub fn local_path(&self, id: &str) -> Option<PathBuf> {
        self.index.get(id)?.path.as_ref().map(PathBuf::from)
    }

    /// 打开 a Markdown file where it is (本机文件): its document id, the one
    /// it already has when it was opened before. A file inside the library
    /// is the library's document.
    pub fn open_local(&mut self, path: &std::path::Path) -> Result<String> {
        let path = path.fs_canonicalize()?;
        // Windows canonical paths are `\\?\C:\…`: keep the ordinary form, which
        // the Explorer and the title show.
        let path = match path
            .to_str()
            .and_then(|p| p.strip_prefix(r"\\?\"))
            .filter(|p| !p.starts_with("UNC\\"))
        {
            Some(p) => PathBuf::from(p),
            None => path,
        };
        anyhow::ensure!(path.fs_is_file(), "File not found");
        let _lock = self.begin_write()?;
        if let Some(rel) = self.top_dir.fs_canonicalize().ok().and_then(|r| {
            path.strip_prefix(r).ok().map(|p| {
                p.components()
                    .map(|c| c.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/")
            })
        }) && let Some((id, _)) = self.index.iter().find(|(_, m)| !m.local() && m.rel == rel)
        {
            let id = id.clone();
            if let Some(m) = self.index.get_mut(&id) {
                m.opened = now();
            }
            self.save_local(&self.local_state())?;
            return Ok(id);
        }
        let key = path.to_string_lossy().into_owned();
        let t = now();
        if let Some((id, m)) = self
            .index
            .iter_mut()
            .find(|(_, m)| m.path.as_deref() == Some(key.as_str()))
        {
            m.opened = t;
            let id = id.clone();
            self.save_index()?;
            return Ok(id);
        }
        if self.flat {
            self.require_markdown_format()?;
        }
        let id = uuid::Uuid::new_v4().to_string();
        // Made and changed as the file was, not when it was first opened here.
        let (made, changed) = crate::vfs::file_times(&path).unwrap_or((t, t));
        self.index.insert(
            id.clone(),
            Meta {
                created: made,
                modified: changed,
                opened: t,
                markdown: true,
                path: Some(key),
                ..Default::default()
            },
        );
        if let Err(e) = self.save_index() {
            self.index.remove(&id);
            return Err(e);
        }
        Ok(id)
    }

    /// Size of the document on disk, plus the local images and files it references.
    pub fn size_of(&self, id: &str, doc: &Document) -> u64 {
        let mut n = crate::vfs::metadata(self.path(id))
            .map(|m| m.len())
            .unwrap_or(0);
        for src in doc.asset_sources() {
            if let Some(p) = image_path_in(&self.top_dir, &src) {
                n += crate::vfs::metadata(p).map(|m| m.len()).unwrap_or(0);
            }
        }
        n
    }

    /// Move a document or folder to the 回收站; `root` is the page whose
    /// deletion takes it along (`None`: deleted itself). A folder takes what
    /// is in it along (deleting those afterwards does nothing more).
    pub fn delete(&mut self, id: &str, root: Option<&str>) -> Result<()> {
        let before = self.warnings.len();
        let (_, r) = self.delete_many(&[(id.to_string(), root.map(str::to_string))]);
        // One page: what went wrong is the error, not a warning.
        if r.is_ok() && self.warnings.len() > before {
            return Err(anyhow::anyhow!(self.warnings.remove(before)));
        }
        r
    }

    /// `delete` for several pages, each with the page whose deletion takes
    /// it along, in order (one whose page is listed and did not go stays). One lock, the
    /// 回收站's index written once before anything moves and the library's
    /// once after, however many there are: each write is synced to the disk,
    /// which can take a good part of a second when the disk is busy.
    /// A page that cannot go is a warning and the others still go. Returns
    /// the pages now gone, and the error that stopped the moves midway.
    pub fn delete_many(&mut self, list: &[(String, Option<String>)]) -> (Vec<String>, Result<()>) {
        let _lock = match self.begin_write() {
            Ok(l) => l,
            Err(e) => return (vec![], Err(e)),
        };
        let mut items: Vec<(String, Option<String>)> = vec![];
        let mut gone: Vec<String> = vec![];
        let mut forgot = false;
        for (id, root) in list {
            if root
                .as_ref()
                .is_some_and(|r| list.iter().any(|(k, _)| k == r) && !gone.contains(r))
            {
                continue;
            }
            // Already taken along by a folder, or deleted before.
            if items.iter().any(|(k, _)| k == id)
                || (!self.index.contains_key(id) && self.trash.contains_key(id))
            {
                gone.push(id.clone());
                continue;
            }
            // 本机文件: only taken off the list; the file is the user's.
            if self.index.get(id).is_some_and(Meta::local) {
                self.index.remove(id);
                self.loaded.borrow_mut().remove(id);
                forgot = true;
                gone.push(id.clone());
                continue;
            }
            if !self.index.contains_key(id) {
                self.warnings
                    .push("This page or folder is no longer here".into());
                continue;
            }
            let ride = root.clone().unwrap_or_else(|| id.clone());
            let mut group = vec![];
            if self.index[id].folder.is_some() && !self.flat {
                let prefix = format!("{}/", self.index[id].rel);
                let mut inside: Vec<(String, usize, bool)> = self
                    .index
                    .iter()
                    .filter(|(_, m)| !m.local() && m.rel.starts_with(&prefix))
                    .map(|(k, m)| (k.clone(), m.rel.matches('/').count(), m.folder.is_some()))
                    .collect();
                // Deepest first, documents before the folder holding them.
                inside.sort_by(|a, b| b.1.cmp(&a.1).then(a.2.cmp(&b.2)).then(a.0.cmp(&b.0)));
                group.extend(
                    inside
                        .into_iter()
                        .map(|(k, _, _)| (k, Some(ride.clone())))
                        .filter(|(k, _)| !items.iter().any(|(x, _)| x == k)),
                );
            }
            group.push((id.clone(), root.clone()));
            // A name taken in the 回收站 by no record of ours keeps this page (and only it)
            // out; a page it has a record of moves aside (`set_aside`).
            match group.iter().find(|(k, _)| {
                !self.trash.contains_key(k) && self.trash_path(k).fs_try_exists().unwrap_or(true)
            }) {
                Some((k, _)) => self.warnings.push(format!(
                    "A note with this ID already exists in Trash and was not overwritten: {k}"
                )),
                None => {
                    items.extend(group);
                    gone.push(id.clone());
                }
            }
        }
        let r = if items.is_empty() {
            Ok(())
        } else {
            self.trash_many(&items, true)
        };
        // A failed move leaves the rest where they were (and still listed).
        if r.is_err() {
            gone.retain(|id| !self.index.contains_key(id));
        }
        if forgot
            && (items.is_empty() || r.is_err())
            && let Err(e) = self.save_index()
        {
            return (gone, Err(e));
        }
        (gone, r)
    }

    /// Take out the files at `rels` (each under the top folder, `/` between names), ones another
    /// app removed from the folder this one mirrors. Pages go to the 回收站 as deleted pages do,
    /// all in one go: each list is written once, not once a file. Any other file (a picture) is
    /// removed: the delete was the person's, in the other app, and the 回收站 shows pages only. A
    /// file with a note's name that is no listed page is left where it is, never removed for good.
    /// A directory this leaves empty goes too: a folder renamed over there would otherwise stay
    /// listed under both names.
    ///
    /// Says for each of `rels` whether it is gone, and the first thing that went wrong. What did
    /// not go is still there, to be tried again.
    pub fn trash_files(&mut self, rels: &[&str]) -> (Vec<bool>, Result<()>) {
        let plain = |rel: &str| {
            !rel.is_empty() && rel.split('/').all(|part| !matches!(part, "" | "." | ".."))
        };
        let pages = |s: &Self| -> Vec<Option<String>> {
            let ids: HashMap<&str, &String> = s
                .index
                .iter()
                .filter(|(_, m)| !m.local())
                .map(|(id, m)| (m.rel.as_str(), id))
                .collect();
            rels.iter()
                .map(|rel| ids.get(rel).filter(|_| plain(rel)).map(|id| (*id).clone()))
                .collect()
        };
        let mut ids = pages(self);
        // Not listed yet, or no page at all: the library looks first, once.
        if rels
            .iter()
            .zip(&ids)
            .any(|(rel, id)| plain(rel) && id.is_none())
        {
            self.list();
            ids = pages(self);
        }
        let list: Vec<(String, Option<String>)> =
            ids.iter().flatten().map(|id| (id.clone(), None)).collect();
        let before = self.warnings.len();
        let (went, mut result) = self.delete_many(&list);
        let went: HashSet<String> = went.into_iter().collect();
        let warned = self.warnings.split_off(before);
        if result.is_ok() && !warned.is_empty() {
            result = Err(anyhow::anyhow!(warned.join("; ")));
        }
        let lock = self.begin_write();
        let gone: Vec<bool> = rels
            .iter()
            .zip(&ids)
            .map(|(rel, id)| {
                let from = self.top_dir.join(rel);
                // A page that could not go keeps its file.
                if let Some(id) = id {
                    return went.contains(id) && !from.fs_is_file();
                }
                let removed = if !plain(rel) {
                    Err(anyhow::anyhow!("Not a path in this folder"))
                } else if !from.fs_is_file() {
                    Ok(())
                } else if rel.rsplit('/').next().and_then(DocKind::of_name).is_some() {
                    // Another case of a listed page's name, on a disk that ignores case, is that
                    // page's own file. No file name here: this goes to the phone's log.
                    Err(anyhow::anyhow!(
                        "A note that is not in the list was left where it is"
                    ))
                } else if let Err(e) = &lock {
                    Err(anyhow::anyhow!("{e}"))
                } else {
                    crate::vfs::remove_file(&from).map_err(Into::into)
                };
                let ok = removed.is_ok();
                if result.is_ok() {
                    result = removed;
                }
                ok
            })
            .collect();
        drop(lock);
        for (rel, _) in rels.iter().zip(&gone).filter(|(_, gone)| **gone) {
            let from = self.top_dir.join(rel);
            for dir in from.ancestors().skip(1).take_while(|d| *d != self.top_dir) {
                // Fails on one that still holds anything, and so on every one above it.
                if crate::vfs::remove_dir(dir).is_err() {
                    break;
                }
            }
        }
        (gone, result)
    }

    /// Keep the text of the page at `rel` (under the top folder, `/` between names) as a version
    /// in History, pinned, before another app's text takes its place. A file that is no page
    /// (a picture) has no History.
    ///
    /// # Errors
    ///
    /// The text could not be read or kept; the file must then not be replaced.
    pub fn keep_file(&mut self, rel: &str) -> Result<()> {
        if self.ids_at(rel).is_empty() {
            self.list();
        }
        let Some(id) = self.ids_at(rel).into_iter().next() else {
            return Ok(());
        };
        let text = crate::vfs::read(self.path(&id))?;
        let ext = if self.is_markdown(&id) { "md" } else { "xml" };
        let now = crate::time::now_ms();
        crate::versions::snapshot_pinned(
            &self.history_base(),
            &id,
            ext,
            &text,
            now,
            self.settings().history_limit(),
            crate::versions::PinReason::Overwritten,
        )?;
        crate::versions::fit_budget(&self.history_base(), now);
        Ok(())
    }

    /// Put one entry in the 回收站: a document's file, or a folder with what is left in it.
    fn trash_one(&mut self, id: &str, root: Option<String>) -> Result<()> {
        self.trash_many(&[(id.to_string(), root)], false)
    }

    /// Put entries in the 回收站 (each with the page whose deletion takes it
    /// along), in order; `record`: for 撤销. The 回收站's index is written
    /// once before anything moves and the library's once after, so a big
    /// folder costs two index writes, not two per document.
    fn trash_many(&mut self, items: &[(String, Option<String>)], record: bool) -> Result<()> {
        for (id, _) in items {
            anyhow::ensure!(safe_entry_id(id), BAD_ID);
        }
        self.set_aside(items.iter().map(|(id, _)| id.as_str()))?;
        let mut trash = self.trash.clone();
        let mut targets = vec![];
        for (id, root) in items {
            let target = self.trash_path(id);
            anyhow::ensure!(
                !target.fs_try_exists()? && !targets.contains(&target),
                "A note with this ID already exists in Trash and was not overwritten: {id}"
            );
            let meta = self.index.get(id).cloned().unwrap_or_default();
            trash.insert(
                id.clone(),
                Trashed {
                    meta,
                    deleted: now(),
                    root: root.clone(),
                },
            );
            targets.push(target);
        }
        crate::vfs::create_dir_all(self.trash_dir())?;
        let left: Vec<String> = items
            .iter()
            .filter_map(|(id, _)| self.index.get(id)?.parent.clone())
            .collect();
        // Persist destination metadata before moving content. An interrupted
        // move leaves extra index entries, never an unindexed trashed file.
        self.write_trash(&trash)?;
        self.trash = trash;
        let mut failed = None;
        for (n, ((id, _), target)) in items.iter().zip(&targets).enumerate() {
            let before = if record { self.file_state(id) } else { None };
            let from = self.path(id);
            let folder = self.index.get(id).is_some_and(|m| m.folder.is_some());
            if (!folder || from.fs_is_dir())
                && let Err(e) = crate::vfs::rename(&from, target)
            {
                failed = Some((n, e));
                break;
            }
            if !folder {
                crate::versions::move_to_trash(&self.history_base(), id);
            }
            self.index.remove(id);
            self.loaded.borrow_mut().remove(id);
            if record {
                self.record_file_change(id, before);
            }
        }
        if let Some((n, _)) = &failed {
            // What did not move stays out of the 回收站.
            for (id, _) in &items[*n..] {
                self.trash.remove(id);
            }
            let _ = self.save_trash();
        }
        self.keep_emptied(left);
        // Content has moved: cleanup failure must not report deletion as failed.
        if (failed.is_none() || failed.as_ref().is_some_and(|(n, _)| *n > 0))
            && let Err(e) = self.save_index()
        {
            self.warnings.push(format!(
                "Note moved to Trash, but the note index could not be cleaned up: {e}"
            ));
        }
        match failed {
            Some((_, e)) => Err(e.into()),
            None => Ok(()),
        }
    }
    /// Moves what the 回收站 holds under each of `ids` to a key of its own, `<id>~<time>`, so that
    /// a page of that id can go in beside it. A file found on disk has the id its path gives it,
    /// so one deleted, made again and deleted again has it both times. The newest keeps the id,
    /// which is what 撤销 and links mean by it. The 回收站's index is written once for them all.
    fn set_aside<'a>(&mut self, ids: impl Iterator<Item = &'a str>) -> Result<()> {
        let again: Vec<&str> = ids
            .filter(|id| self.index.contains_key(*id) && self.trash.contains_key(*id))
            .collect();
        if again.is_empty() {
            return Ok(());
        }
        let mut trash = self.trash.clone();
        let mut moves = vec![];
        let mut n = meta::now_ms();
        for id in again {
            let Some(older) = trash.get(id).cloned() else {
                continue;
            };
            while trash.contains_key(&format!("{id}~{n}")) {
                n += 1;
            }
            let key = format!("{id}~{n}");
            for t in trash.values_mut() {
                if t.root.as_deref() == Some(id) {
                    t.root = Some(key.clone());
                }
            }
            trash.insert(key.clone(), older);
            moves.push((id, self.trash_path(id), key));
        }
        // Every record before a file moves: a move cut off leaves a spare record, never a
        // file without one.
        self.write_trash(&trash)?;
        self.trash = trash;
        for (id, from, key) in moves {
            match crate::vfs::rename(&from, self.trash_path(&key)) {
                Ok(()) => {}
                // Its file has not arrived here.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
            crate::versions::rekey_trash(&self.history_base(), id, &key);
            self.trash.remove(id);
        }
        Ok(())
    }

    /// Gives each note and folder a sync round renamed on disk, (old rel, new rel) for each
    /// file, its new path, so its versions, colour and place stay with it. Run before anything
    /// lists the folder: a list would take the new path for a new note.
    ///
    /// `numbered`: the files took another name, a number, and not only a new spelling of
    /// theirs, so the links to them follow, as after a rename here (links ignore case, so a new
    /// spelling needs none). Run before the round writes anything: every link there is means
    /// this device's file.
    ///
    /// # Errors
    /// If the library cannot be locked or its index written.
    pub fn follow_sync_renames(
        &mut self,
        renamed: &[(String, String)],
        numbered: bool,
    ) -> Result<()> {
        if self.flat || renamed.is_empty() {
            return Ok(());
        }
        let _lock = self.begin_write()?;
        // The folders whose spelling changed are read off the files in them.
        let mut moved: HashMap<&str, &str> = HashMap::new();
        for (from, to) in renamed {
            // A numbered file is moved below, with its links.
            if !numbered {
                moved.insert(from, to);
            }
            for ((end, _), (new_end, _)) in from.match_indices('/').zip(to.match_indices('/')) {
                if from[..end] != to[..new_end] {
                    moved.insert(&from[..end], &to[..new_end]);
                }
            }
        }
        let mut changed = false;
        for m in self.index.values_mut().filter(|m| !m.local()) {
            if let Some(to) = moved.get(m.rel.as_str()) {
                m.rel = (*to).to_string();
                changed = true;
            }
        }
        if changed {
            derive_tree(&mut self.index);
            self.save_index()?;
        }
        if numbered {
            self.follow_sync_numbers(renamed)?;
        }
        Ok(())
    }

    /// Reads the index again where another copy of the library wrote it, so a note it moved is
    /// read where it is now. Before a note's file is looked at for a change from outside: a
    /// sync that numbered it leaves another note at its old path.
    ///
    /// # Errors
    /// If the library cannot be locked.
    pub fn take_in_moves(&mut self) -> Result<()> {
        self.begin_write().map(drop)
    }

    /// Which note each file is, by path: what Delu Sync is told, so that it follows a note that
    /// was moved or renamed, here or by another app. Lists the folder first, reading no note.
    /// `None` in a folder that is no library.
    ///
    /// An id that is also in the Trash is on another file here (a name used again): it is given
    /// with a mark, so it is not taken for the note that was deleted.
    pub fn note_ids(&mut self) -> Option<BTreeMap<String, String>> {
        if self.flat {
            return None;
        }
        self.list_with(None, false);
        let paired = load_paired(&self.paired_file());
        let notes = self
            .index
            .iter()
            .filter(|(_, m)| !m.local() && m.folder.is_none())
            .map(|(id, m)| {
                let mark = if self.trash.contains_key(id) { "'" } else { "" };
                // Carried to another file by a guess: not the file the id was on.
                let count = paired.get(id).map(|n| format!("+{n}")).unwrap_or_default();
                (m.rel.clone(), format!("{id}{mark}{count}"))
            });
        Some(notes.collect())
    }

    fn paired_file(&self) -> PathBuf {
        self.internal()
            .join("local")
            .join(&self.me.id)
            .join("paired.json")
    }

    /// Counts that these ids went to other files by what the files read. This computer's alone.
    fn note_paired(&self, ids: &[String]) -> Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let path = self.paired_file();
        let mut paired = load_paired(&path);
        for id in ids {
            *paired.entry(id.clone()).or_default() += 1;
        }
        if let Some(dir) = path.parent() {
            crate::vfs::create_private_dir_all(dir)?;
        }
        crate::vfs::write_private(&path, &serde_json::to_vec(&paired)?)?;
        Ok(())
    }

    /// What `relocate` does, for files the sync engine has already moved. A picture or another
    /// file that is no page is not in the index: only the links to it move.
    fn follow_sync_numbers(&mut self, renamed: &[(String, String)]) -> Result<()> {
        let mut moves = vec![];
        let mut files = vec![];
        for (from, to) in renamed {
            match self
                .index
                .iter()
                .find(|(_, m)| !m.local() && m.folder.is_none() && m.rel == *from)
            {
                Some((id, _)) => moves.push((id.clone(), to.clone())),
                None => files.push((from.clone(), to.clone())),
            }
        }
        let mut plan = self.plan_relocate(&moves, &files)?;
        if !moves.is_empty() {
            let cands: Vec<String> = plan.job.cands_ids().map(str::to_string).collect();
            let mut log = self.journal_rename(None, &moves, &plan.new_rel, &cands)?;
            self.journal_renamed(&mut log);
            plan.job.log = Some(log);
        }
        self.land_relocate(plan)
    }

    /// The shared post-sync pass (
    /// after a sync round has landed, classify the hinted
    /// notes (the paths the round's hooks recorded as removed)
    /// against a fresh rescan — live ids (renames/moves with synced
    /// meta) untouched, exact/similar/case-fold re-pairings carried
    /// to their new path under the old id, ambiguous pairings
    /// reported and left alone, and only true deletes trashed, from
    /// the newest pinned pre-sync snapshot (whose hash matches the
    /// hint, else the newest snapshot). The rescan runs before the
    /// lock (it locks for itself; holding `begin_write` across it
    /// would self-deadlock on the flock); every apply rechecks
    /// liveness under `begin_write()` and rolls back per id on
    /// failure, so a failed id is retried next round. Hints are the
    /// trigger (R3-B1), never trusted for identity: classification
    /// re-derives it by id/hash under the lock. Notes missing from
    /// disk without a hint are never classified. Flat libraries are
    /// out of scope (D3): an empty report. `now_ms` is an input.
    pub fn finish_sync_removed(
        &mut self,
        hints: &[crate::sync_removed::VanishedHint],
        now_ms: u64,
    ) -> Result<crate::sync_removed::RemovedReport> {
        self.finish_removed(hints, now_ms, true)
    }

    /// [`Self::finish_sync_removed`] after a Delu Sync round: the engine said what was renamed,
    /// so no text pairs a removed note with a new one.
    ///
    /// # Errors
    /// As [`Self::finish_sync_removed`].
    pub fn finish_told_removed(
        &mut self,
        hints: &[crate::sync_removed::VanishedHint],
        now_ms: u64,
    ) -> Result<crate::sync_removed::RemovedReport> {
        self.finish_removed(hints, now_ms, false)
    }

    fn finish_removed(
        &mut self,
        hints: &[crate::sync_removed::VanishedHint],
        now_ms: u64,
        by_text: bool,
    ) -> Result<crate::sync_removed::RemovedReport> {
        use crate::sync_removed::{Classification, NoteSnap, RemovedReport, hash_bytes, line_set};
        let mut report = RemovedReport::default();
        if self.flat {
            return Ok(report);
        }
        // R3-B1: the trigger is the hints — paths this round's hooks
        // recorded as removed (landed removes / presync paths) — never
        // a whole-index diff. A note missing from disk for any other
        // reason (folder unmounted, another app's sync, a paused or
        // refused round) is not this pass's business: with no hints
        // the pass is a no-op and does not even rescan.
        if hints.is_empty() {
            return Ok(report);
        }
        let base = self.history_base();
        // Indexed-before, as loaded: notes only (folders classify by
        // their children; locals are never the library's to trash).
        let before_folders: std::collections::HashSet<String> = self
            .index
            .iter()
            .filter(|(_, m)| m.folder.is_some())
            .map(|(id, _)| id.clone())
            .collect();
        let mut before_meta: std::collections::HashMap<String, Meta> =
            std::collections::HashMap::new();
        let mut before_snaps: Vec<NoteSnap> = vec![];
        for (id, meta) in &self.index {
            if meta.folder.is_some() || meta.local() {
                continue;
            }
            // Only hinted notes classify (hints are the trigger; the
            // rescan below still decides rename vs delete by id).
            let hinted = hints
                .iter()
                .any(|h| h.id.as_deref() == Some(id.as_str()) || h.path == meta.rel);
            if !hinted {
                continue;
            }
            before_meta.insert(id.clone(), meta.clone());
            let hint = hints
                .iter()
                .find(|h| h.id.as_deref() == Some(id.as_str()) || h.path == meta.rel);
            let pinned = self.presync_bytes(&base, id);
            let chosen = pinned.filter(|b| {
                hint.is_none_or(|h| h.content_hash.is_empty() || hash_bytes(b) == h.content_hash)
            });
            let (hash, lines) = if let Some(bytes) = &chosen {
                (hash_bytes(bytes), line_set(bytes))
            } else if let Ok(bytes) = crate::vfs::read(self.path(id)) {
                (hash_bytes(&bytes), line_set(&bytes))
            } else if let Some(hint) = hint {
                (hint.content_hash.clone(), vec![])
            } else {
                (String::new(), vec![])
            };
            // With no text, only the path (a change of capitals) pairs it.
            let (hash, lines) = if by_text {
                (hash, lines)
            } else {
                (String::new(), vec![])
            };
            before_snaps.push(NoteSnap {
                id: id.clone(),
                path: meta.rel.clone(),
                hash,
                lines,
            });
        }
        if before_snaps.is_empty() {
            return Ok(report);
        }
        // Fresh rescan: synced meta renames resolve to live ids here.
        let _ = self.list();
        let after_snaps: Vec<NoteSnap> = self
            .index
            .iter()
            .filter(|(_, m)| m.folder.is_none() && !m.local())
            .map(|(id, meta)| {
                let (hash, lines) = match crate::vfs::read(self.path(id)) {
                    Ok(bytes) => (hash_bytes(&bytes), line_set(&bytes)),
                    Err(_) => (String::new(), vec![]),
                };
                NoteSnap {
                    id: id.clone(),
                    path: meta.rel.clone(),
                    hash,
                    lines,
                }
            })
            .collect();
        let classifications = crate::sync_removed::classify(&before_snaps, &after_snaps);
        // Everything from here is under the write lock, rechecked.
        let _lock = self.begin_write()?;
        let deleted_secs = if now_ms > 0 { now_ms / 1000 } else { now() };
        let mut dirty = false;
        // The ids this pass carries to a file it took for theirs by its text.
        let mut paired: Vec<String> = vec![];
        for class in classifications {
            match class {
                Classification::Live(_) => {}
                Classification::Ambiguous(id) => report.ambiguous.push(id),
                Classification::Renamed { from, to_path } => {
                    if self.index.contains_key(&from) {
                        continue;
                    }
                    let Some(meta) = before_meta.get(&from).cloned() else {
                        continue;
                    };
                    match self
                        .ids_at(&to_path)
                        .into_iter()
                        .find(|other| other != &from)
                    {
                        Some(fresh) => {
                            self.index.remove(&fresh);
                            let mut carried = meta;
                            carried.rel = to_path.clone();
                            // Another name, not only other capitals: its text told it.
                            if before_meta
                                .get(&from)
                                .is_some_and(|was| was.rel.to_lowercase() != to_path.to_lowercase())
                            {
                                paired.push(from.clone());
                            }
                            self.index.insert(from.clone(), carried);
                            dirty = true;
                            report.renamed.push((from, to_path));
                        }
                        None => {
                            report.failed.push((
                                from.clone(),
                                "rename target changed under the lock".into(),
                            ));
                            self.index.entry(from).or_insert(meta);
                            dirty = true;
                        }
                    }
                }
                Classification::Deleted(id) => {
                    if self.index.contains_key(&id) || self.trash.contains_key(&id) {
                        continue;
                    }
                    let Some(meta) = before_meta.get(&id).cloned() else {
                        continue;
                    };
                    let hint = hints
                        .iter()
                        .find(|h| h.id.as_deref() == Some(id.as_str()) || h.path == meta.rel);
                    let bytes = self
                        .presync_bytes(&base, &id)
                        .filter(|b| {
                            hint.is_none_or(|h| {
                                h.content_hash.is_empty() || hash_bytes(b) == h.content_hash
                            })
                        })
                        .or_else(|| self.presync_bytes(&base, &id))
                        .or_else(|| self.newest_bytes(&base, &id));
                    let Some(bytes) = bytes else {
                        // Nothing to trash from: never invent content.
                        // History (empty) is left alone, not purged.
                        report.ambiguous.push(id);
                        continue;
                    };
                    let root = meta.parent.clone().filter(|parent| {
                        before_folders.contains(parent)
                            && !self.index.get(parent).is_some_and(|m| m.folder.is_some())
                    });
                    let target = self
                        .internal()
                        .join("trash")
                        .join(format!("{id}.{}", ext_of(&meta)));
                    let mut trash = self.trash.clone();
                    trash.insert(
                        id.clone(),
                        Trashed {
                            meta: meta.clone(),
                            deleted: deleted_secs,
                            root,
                        },
                    );
                    let applied: Result<()> = (|| {
                        crate::vfs::create_dir_all(self.trash_dir())?;
                        self.write_trash(&trash)?;
                        self.trash = trash;
                        write_atomic(&target, &bytes)
                    })();
                    if let Err(e) = applied {
                        // Roll back this id only: record and file gone,
                        // History left in place, index entry kept so
                        // the next round's pass retries it.
                        self.trash.remove(&id);
                        let _ = self.save_trash();
                        let _ = crate::vfs::remove_file(&target);
                        self.index.entry(id.clone()).or_insert(meta);
                        dirty = true;
                        report.failed.push((id, e.to_string()));
                        continue;
                    }
                    crate::versions::move_to_trash(&base, &id);
                    self.index.remove(&id);
                    self.loaded.borrow_mut().remove(&id);
                    self.parsed.remove(&id);
                    dirty = true;
                    report.trashed.push((id, meta.rel.clone()));
                }
            }
        }
        if dirty {
            derive_tree(&mut self.index);
            if let Err(e) = self.save_index() {
                self.warnings
                    .push(format!("Sync-removed pass could not save the index: {e}"));
            }
        }
        // Never fails a pass that has done its work: without the count, sync may take the
        // pairing for a rename, as before.
        if let Err(e) = self.note_paired(&paired) {
            self.warnings.push(format!("paired.json: {e}"));
        }
        Ok(report)
    }

    /// The newest pre-sync-pinned snapshot of `id`, as bytes.
    fn presync_bytes(&self, base: &Path, id: &str) -> Option<Vec<u8>> {
        let dir = base.join("history").join(id);
        crate::versions::list(base, id, false)
            .iter()
            .find(|v| {
                crate::vfs::read(dir.join(format!("{}.pin", v.name)))
                    .is_ok_and(|b| b.trim_ascii() == b"presync")
            })
            .and_then(|v| crate::versions::read_bytes(base, id, &v.name, false).ok())
    }

    /// The newest snapshot of `id` of any kind, as bytes.
    fn newest_bytes(&self, base: &Path, id: &str) -> Option<Vec<u8>> {
        let first = crate::versions::list(base, id, false).into_iter().next()?;
        crate::versions::read_bytes(base, id, &first.name, false).ok()
    }

    pub fn trash_dir(&self) -> PathBuf {
        let d = self.internal().join("trash");
        let _ = crate::vfs::create_dir_all(&d);
        d
    }

    /// A trashed document's file, `<id>.xml` / `<id>.md`; a folder's, `<id>/`.
    fn trash_path(&self, id: &str) -> PathBuf {
        let meta = self
            .trash
            .get(id)
            .map(|t| &t.meta)
            .or_else(|| self.index.get(id));
        let dir = self.internal().join("trash");
        match meta {
            Some(m) if m.folder.is_some() => dir.join(id),
            m => dir.join(format!("{id}.{}", m.map_or("xml", ext_of))),
        }
    }

    fn save_trash(&self) -> Result<()> {
        self.write_trash(&self.trash)
    }

    /// Keep `trash` as the 回收站: `trash/index.json`, or in FORMAT 6 this
    /// device's fields (sync.md 3.3) — `trashed` for what went in, `null`
    /// for what came back, and a `purged` tombstone for what is gone for good.
    fn write_trash(&self, trash: &HashMap<String, Trashed>) -> Result<()> {
        crate::vfs::create_dir_all(self.trash_dir())?;
        if !self.v6 {
            return save_json(&self.trash_index_file(), trash);
        }
        let purging = std::mem::take(&mut *self.purging.borrow_mut());
        let seen = self.seen_trash.borrow().clone();
        let mut changes = vec![];
        for (id, t) in trash {
            let v = meta::trashed_value(t);
            if seen.get(id) != Some(&v) {
                changes.push((id.clone(), "trashed".to_string(), v));
            }
        }
        for id in seen.keys().filter(|id| !trash.contains_key(*id)) {
            changes.push(if purging.contains(id) {
                (
                    id.clone(),
                    "purged".to_string(),
                    serde_json::Value::from(now()),
                )
            } else {
                (id.clone(), "trashed".to_string(), serde_json::Value::Null)
            });
        }
        if changes.is_empty() {
            return Ok(());
        }
        changes.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
        meta::commit_over(
            &self.top_dir,
            &self.me,
            &self.clock,
            &mut self.merged.borrow_mut(),
            changes,
            &mut vec![],
        )?;
        *self.seen_trash.borrow_mut() = trash
            .iter()
            .map(|(id, t)| (id.clone(), meta::trashed_value(t)))
            .collect();
        Ok(())
    }

    /// `id` and the pages deleted along with it.
    fn trash_group(&self, id: &str) -> Vec<String> {
        let mut out = vec![id.to_string()];
        out.extend(
            self.trash
                .iter()
                .filter(|(k, t)| t.root.as_deref() == Some(id) && k.as_str() != id)
                .map(|(k, _)| k.clone()),
        );
        out
    }

    /// The 回收站, newest first: one row per deleted page (its child pages
    /// ride along). Files trashed by older versions are adopted, and pages
    /// past the 自动删除 days (`Settings::trash_days`) are removed for good.
    pub fn list_trash(&mut self) -> Vec<TrashEntry> {
        let _lock = match self.begin_write() {
            Ok(lock) => Some(lock),
            Err(e) => {
                self.warnings
                    .push(format!("Could not lock the library: {e}"));
                None
            }
        };
        let dir = self.internal().join("trash");
        let _ = crate::vfs::create_dir_all(&dir);
        let mut dirty = false;
        let mut on_disk = HashSet::new();
        // Unreadable folder: list what the index knows, and leave it alone.
        let listed = crate::vfs::read_dir(&dir);
        let mut readable = listed.is_ok();
        if let Ok(rd) = listed {
            for entry in rd {
                let e = match entry {
                    Ok(e) => e,
                    Err(e) => {
                        readable = false;
                        self.warnings
                            .push(format!("Could not fully read the Trash directory: {e}"));
                        continue;
                    }
                };
                let p = e.path();
                if p.fs_is_dir() {
                    if let Some(id) = p.file_name().and_then(|s| s.to_str()) {
                        on_disk.insert(id.to_string());
                    }
                    continue;
                }
                let Some((kind, markdown)) = p
                    .file_name()
                    .and_then(|s| s.to_str())
                    .and_then(DocKind::of_name)
                else {
                    continue;
                };
                let Some(id) = p.file_stem().and_then(|s| s.to_str()).map(str::to_string) else {
                    continue;
                };
                if !safe_entry_id(&id) {
                    continue;
                }
                // FORMAT 6: a file whose record has not arrived yet waits for it.
                if !self.trash.contains_key(&id) && !self.v6 {
                    let t = e
                        .metadata()
                        .ok()
                        .and_then(|m| m.modified().ok())
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map(|d| d.as_secs())
                        .unwrap_or_else(now);
                    // Modification time is not deletion time. Recovered orphans
                    // get a full retention period instead of immediate expiry.
                    let meta = Meta {
                        created: t,
                        modified: t,
                        markdown,
                        kind,
                        name: (markdown || !kind.is_doc()).then(|| "Untitled".into()),
                        ..Default::default()
                    };
                    self.trash.insert(
                        id.clone(),
                        Trashed {
                            meta,
                            deleted: now(),
                            root: None,
                        },
                    );
                    dirty = true;
                }
                on_disk.insert(id);
            }
        }
        // FORMAT 6: a record whose file has not arrived yet is kept, only not shown.
        if readable && !self.v6 {
            let before = self.trash.len();
            self.trash
                .retain(|id, t| t.meta.folder.is_some() || on_disk.contains(id));
            dirty |= self.trash.len() != before;
        }
        let cutoff = now().saturating_sub(self.settings().trash_days() * 86_400);
        let expired: Vec<String> = self
            .trash
            .iter()
            .filter(|(_, t)| t.deleted <= cutoff)
            .map(|(k, _)| k.clone())
            .collect();
        let mut gone = BTreeSet::new();
        for id in expired.into_iter().filter(|_| _lock.is_some()) {
            let p = self.trash_path(&id);
            self.drafted_notes(&p, &mut gone);
            let r = if p.fs_is_dir() {
                crate::vfs::remove_dir_all(&p)
            } else {
                crate::vfs::remove_file(&p)
            };
            match r {
                Ok(()) => {
                    self.trash.remove(&id);
                    self.purging.borrow_mut().insert(id.clone());
                    dirty = true;
                    self.purge_history(&id);
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    self.trash.remove(&id);
                    self.purging.borrow_mut().insert(id.clone());
                    dirty = true;
                    self.purge_history(&id);
                }
                Err(e) => self
                    .warnings
                    .push(format!("Could not remove expired Trash note {id}: {e}")),
            }
        }
        if dirty
            && _lock.is_some()
            && let Err(e) = self.save_trash()
        {
            self.warnings
                .push(format!("Could not save Trash index: {e}"));
        }
        self.drop_drafts(gone);
        let mut out: Vec<TrashEntry> = self
            .trash
            .iter()
            .filter(|(_, t)| t.root.as_ref().is_none_or(|r| !self.trash.contains_key(r)))
            .filter(|(id, t)| {
                !self.v6 || !readable || t.meta.folder.is_some() || on_disk.contains(*id)
            })
            .map(|(id, t)| {
                let doc = if t.meta.named_by_file()
                    || t.meta.folder.is_some()
                    || crate::vfs::is_dataless(&self.trash_path(id))
                {
                    Document::default()
                } else {
                    crate::vfs::read_to_string(self.trash_path(id))
                        .ok()
                        .and_then(|x| docxml::parse(&x).ok())
                        .unwrap_or_default()
                };
                TrashEntry {
                    id: id.clone(),
                    title: t
                        .meta
                        .folder
                        .clone()
                        .or_else(|| t.meta.name.clone())
                        .unwrap_or_else(|| doc.title.text.clone()),
                    icon: doc.icon.clone(),
                    deleted: t.deleted,
                    parent: t.meta.parent.clone(),
                    meta: t.meta.clone(),
                    top: self.key.clone(),
                }
            })
            .collect();
        out.sort_by(|a, b| b.deleted.cmp(&a.deleted).then_with(|| a.id.cmp(&b.id)));
        out
    }

    /// 恢复: put a deleted page (and the pages that went with it) back. True
    /// when its parent page is gone, so it landed at the top of 我的文档库.
    pub fn restore(&mut self, id: &str) -> Result<bool> {
        let _lock = self.begin_write()?;
        anyhow::ensure!(self.trash.contains_key(id), "This note is not in Trash");
        let mut group = self.trash_group(id);
        // Folders before what is in them.
        let up: HashMap<String, Option<String>> = group
            .iter()
            .map(|k| {
                let parent = self.trash.get(k).and_then(|t| t.meta.parent.clone());
                (own_id(k).to_string(), parent)
            })
            .collect();
        let depth = |k: &String| {
            let mut n = 0;
            let mut p = up.get(own_id(k)).cloned().flatten();
            while let Some(q) = p.filter(|_| n < 64) {
                n += 1;
                p = up.get(&q).cloned().flatten();
            }
            n
        };
        group.sort_by_key(|k| (depth(k), k.clone()));
        let parent = self.trash.get(id).and_then(|t| t.meta.parent.clone());
        let moved = parent.as_ref().is_some_and(|p| !self.index_has(p));
        // The id each came back under, for what was inside it.
        let mut landed: HashMap<String, String> = HashMap::new();
        for k in &group {
            let Some(t) = self.trash.get(k) else { continue };
            let parent = if k == id && moved {
                None
            } else {
                t.meta
                    .parent
                    .clone()
                    .map(|p| landed.get(&p).cloned().unwrap_or(p))
                    .filter(|p| self.index.get(p).is_some_and(|m| m.folder.is_some()))
            };
            let now_under = self.untrash(k, parent, None).with_context(|| {
                format!("Could not restore note {k}. Notes already restored remain in Documents.")
            })?;
            landed.insert(own_id(k).to_string(), now_under);
        }
        if let Err(e) = self.save_trash() {
            self.warnings.push(format!(
                "Note restored, but the Trash index could not be cleaned up: {e}"
            ));
        }
        Ok(moved)
    }

    /// Bring one entry back from the 回收站 into folder `parent`, under its
    /// old name (numbered when taken); `place` overrides its position.
    /// Its links are rewritten for where it lands. Returns the id it has now: its own, or a
    /// new one when another page or file has that.
    fn untrash(
        &mut self,
        key: &str,
        parent: Option<String>,
        place: Option<(u64, Option<u64>)>,
    ) -> Result<String> {
        let t = self
            .trash
            .get(key)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("The item to restore is no longer in Trash"))?;
        anyhow::ensure!(safe_entry_id(key), BAD_ID);
        let src = self.trash_path(key);
        let own = own_id(key);
        let fresh = || uuid::Uuid::new_v4().to_string();
        let root = self.top_dir.fs_canonicalize()?;
        anyhow::ensure!(
            src.parent()
                .ok_or_else(|| anyhow::anyhow!("Note not found"))?
                .fs_canonicalize()?
                .starts_with(&root)
                && !src
                    .fs_symlink_metadata()
                    .is_ok_and(|m| m.file_type().is_symlink()),
            OUTSIDE
        );
        // A 本机文件 is only taken off the list when deleted, never put here: a record with a
        // path outside came from elsewhere, and what it holds lands in the library, not there.
        let outside = t.meta.path.is_some();
        if self.flat {
            let mut meta = t.meta.clone();
            meta.path = None;
            meta.parent = parent;
            if let Some((order, top_order)) = place {
                meta.order = order;
                meta.top_order = top_order;
            }
            let folder = meta.folder.is_some();
            let id = if self.index.contains_key(own) {
                fresh()
            } else {
                own.to_string()
            };
            if !folder {
                let docs = self.top_dir.join("docs");
                anyhow::ensure!(docs.fs_canonicalize()?.starts_with(&root), OUTSIDE);
                let to = docs.join(format!("{id}.{}", ext_of(&meta)));
                anyhow::ensure!(
                    to.fs_symlink_metadata()
                        .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound),
                    "A note with this ID already exists in Documents and was not overwritten: {id}"
                );
                crate::vfs::rename_new(&src, &to)?;
            }
            self.index.insert(id.clone(), meta);
            self.trash.remove(key);
            if !folder {
                crate::versions::rekey_trash(&self.history_base(), key, &id);
                crate::versions::restore_from_trash(&self.history_base(), &id);
            }
            self.save_index()?;
            self.record_file_change(&id, None);
            if outside {
                self.warnings.push(FROM_OUTSIDE.into());
            }
            return Ok(id);
        }
        let dir = parent
            .as_ref()
            .and_then(|p| self.index.get(p))
            .map(|m| m.rel.clone())
            .unwrap_or_default();
        // Its folder gone from the disk meanwhile: at the top, as `restore` puts it when it knows.
        let (dir, parent) = if self.abs(&dir).fs_is_dir() {
            (dir, parent)
        } else {
            (String::new(), None)
        };
        anyhow::ensure!(
            self.abs(&dir).fs_canonicalize()?.starts_with(&root),
            OUTSIDE
        );
        let mut meta = t.meta.clone();
        meta.path = None;
        let text = if meta.folder.is_none() && !meta.named_by_file() {
            crate::vfs::read_to_string(&src).ok()
        } else {
            None
        };
        // Read where it was, so relative links resolve as they did.
        let doc = text
            .as_deref()
            .filter(|x| x.contains("type=\"doc\""))
            .and_then(|x| {
                let mut d = docxml::parse(x).ok()?;
                self.links_to_ids(&self.abs(parent_rel(&t.meta.rel)), None, &mut d);
                Some(d)
            });
        let rel = if let Some(name) = &meta.folder {
            let rel = join_rel(
                &dir,
                &self.free_name(&dir, &file_name_for(name), None, None),
            );
            if src.fs_is_dir() {
                crate::vfs::rename_new(&src, &self.abs(&rel))?;
            } else {
                crate::vfs::create_dir_all(self.abs(&rel))?;
            }
            rel
        } else {
            let stem = stem_of(base_name(&t.meta.rel));
            let base = if !t.meta.rel.is_empty() {
                file_name_for(if meta.named_by_file() {
                    stem
                } else {
                    layout::unnumbered(stem)
                })
            } else if meta.named_by_file() {
                file_name_for(meta.name.as_deref().unwrap_or(""))
            } else {
                file_name_for(
                    &text
                        .as_deref()
                        .and_then(|x| docxml::parse(x).ok())
                        .map(|d| d.title.text)
                        .unwrap_or_default(),
                )
            };
            let rel = join_rel(
                &dir,
                &self.free_name(&dir, &base, Some(ext_of(&meta)), None),
            );
            crate::vfs::rename_new(&src, &self.abs(&rel))?;
            rel
        };
        // Its own id is taken when a page has it, or when a file is where the id comes from.
        let home = match &t.meta.folder {
            Some(_) => format!("{}/", t.meta.rel.trim_end_matches('/')),
            None => t.meta.rel.clone(),
        };
        let taken = self.index.contains_key(own)
            || (own == meta::path_id(&home)
                && rel != t.meta.rel
                && self.abs(&t.meta.rel).fs_exists());
        let id = if taken { fresh() } else { own.to_string() };
        meta.rel = rel;
        meta.parent = parent;
        if let Some((order, top_order)) = place {
            meta.order = order;
            meta.top_order = top_order;
        }
        self.index.insert(id.clone(), meta);
        derive_tree(&mut self.index);
        self.trash.remove(key);
        crate::versions::rekey_trash(&self.history_base(), key, &id);
        crate::versions::restore_from_trash(&self.history_base(), &id);
        if let Some(doc) = doc {
            let out = self.serialize_doc(&id, &doc, None);
            if text.as_deref() != Some(out.as_str()) {
                // Its links rewritten for where it is now: the page as it went to the 回收站 stays a version (#488).
                if let Some(t) = &text {
                    self.keep_version(&id, t, true, true);
                }
                if let Err(e) = write_atomic(&self.path(&id), out.as_bytes()) {
                    self.warnings
                        .push(format!("Could not update links in the restored note: {e}"));
                }
            }
        }
        self.save_index()?;
        self.record_file_change(&id, None);
        if outside {
            self.warnings.push(FROM_OUTSIDE.into());
        }
        Ok(id)
    }

    fn index_has(&self, id: &str) -> bool {
        let Some(m) = self.index.get(id) else {
            return false;
        };
        if m.folder.is_some() {
            return self.flat || self.abs(&m.rel).fs_is_dir();
        }
        #[cfg(test)]
        crate::store::DISK_LOOKUPS.with(|n| n.set(n.get() + 1));
        self.path(id).fs_exists()
    }

    /// 彻底删除 a page from the 回收站, with the pages that went with it.
    pub fn purge(&mut self, id: &str) -> Result<()> {
        self.purge_many(&[id.to_string()])
    }

    /// Deletes for good the History emptied with a page from the 回收站, unless a page that is
    /// not in it has the id.
    fn purge_history(&self, id: &str) {
        if !self.index.contains_key(id) {
            crate::versions::purge(&self.history_base(), id);
        }
    }

    /// `purge` several pages (清空回收站), in order, stopping at the first
    /// that fails. The 回收站's index is written once at the end: a crash
    /// midway leaves entries whose files are gone, which `list_trash` drops.
    pub fn purge_many(&mut self, ids: &[String]) -> Result<()> {
        let _lock = self.begin_write()?;
        let mut r = Ok(());
        let mut gone = BTreeSet::new();
        'pages: for id in ids {
            if !safe_entry_id(id) {
                continue;
            }
            // FORMAT 6: a file whose record has not arrived yet goes for good all the same.
            if !self.trash.contains_key(id) {
                for p in self.unrecorded_trash(id) {
                    self.drafted_notes(&p, &mut gone);
                    let removed = if p.fs_symlink_metadata().is_ok_and(|m| m.is_dir()) {
                        crate::vfs::remove_dir_all(&p)
                    } else {
                        crate::vfs::remove_file(&p)
                    };
                    if let Err(e) = removed
                        && e.kind() != std::io::ErrorKind::NotFound
                    {
                        r = Err(e.into());
                        break 'pages;
                    }
                }
                self.purge_history(id);
                continue;
            }
            for k in self.trash_group(id) {
                let p = self.trash_path(&k);
                self.drafted_notes(&p, &mut gone);
                let removed = if p.fs_is_dir() {
                    crate::vfs::remove_dir_all(&p)
                } else {
                    crate::vfs::remove_file(&p)
                };
                match removed {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => {
                        r = Err(e.into());
                        break 'pages;
                    }
                }
                self.trash.remove(&k);
                self.purging.borrow_mut().insert(k.clone());
                self.purge_history(&k);
            }
        }
        let saved = self.save_trash();
        self.drop_drafts(gone);
        r.and(saved)
    }

    fn drafts_file(&self, note: &str) -> PathBuf {
        self.top_dir.join(format!(".delu/drafts/{note}.json"))
    }

    /// Adds the ids of the notes at `page` (a file, or a folder with all that is in it) that
    /// have half-typed replies kept, to be read before the page goes for good. Links are not
    /// followed: what they lead to stays.
    fn drafted_notes(&self, page: &Path, out: &mut BTreeSet<String>) {
        if !self.top_dir.join(".delu/drafts").fs_is_dir() {
            return;
        }
        let Ok(kind) = page.fs_symlink_metadata() else {
            return;
        };
        if kind.is_dir() {
            for e in crate::vfs::read_dir(page).into_iter().flatten().flatten() {
                self.drafted_notes(&e.path(), out);
            }
        } else if kind.is_file()
            && let Some(did) = note_id_in(page)
            && safe_entry_id(&did)
            && self.drafts_file(&did).fs_exists()
        {
            out.insert(did);
        }
    }

    /// A note gone for good takes its half-typed replies with it. `gone` were found in what
    /// was removed; an id still carried, in the library or in the 回收站, keeps them.
    fn drop_drafts(&self, mut gone: BTreeSet<String>) {
        if gone.is_empty() {
            return;
        }
        for (k, m) in &self.index {
            if m.folder.is_none()
                && let Some(did) = self
                    .cached_note_id(k)
                    .unwrap_or_else(|| note_id_in(&self.path(k)))
            {
                gone.remove(&did);
            }
        }
        let mut trashed = BTreeSet::new();
        self.drafted_notes(&self.trash_dir(), &mut trashed);
        for did in gone.difference(&trashed) {
            let _ = crate::vfs::remove_file(self.drafts_file(did));
        }
    }

    /// What is in the 回收站 under `id` (a `safe_entry_id`) though no record names it:
    /// `<id>.<a kind's extension>`, or a folder `<id>`.
    fn unrecorded_trash(&self, id: &str) -> Vec<PathBuf> {
        crate::vfs::read_dir(self.internal().join("trash"))
            .map(|rd| {
                rd.flatten()
                    .map(|e| e.path())
                    .filter(|p| {
                        p.file_name().and_then(|s| s.to_str()).is_some_and(|n| {
                            n == id || (DocKind::of_name(n).is_some() && stem_of(n) == id)
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Copy a DocxXML file into the library under a fresh id.
    pub fn import(&mut self, path: &std::path::Path) -> Result<String> {
        self.import_into(path, None)
    }

    /// `import` into folder `parent`.
    pub fn import_into(&mut self, path: &std::path::Path, parent: Option<&str>) -> Result<String> {
        let xml = crate::vfs::read_to_string(path)?;
        self.create_copy(&docxml::parse(&xml)?, false, parent)
    }

    pub fn set_width(&mut self, id: &str, width: PageWidth) -> Result<()> {
        let _lock = self.begin_write()?;
        if let Some(m) = self.index.get_mut(id) {
            m.width = width;
        }
        self.save_index()
    }

    pub fn update_meta(&mut self, id: &str, f: impl FnOnce(&mut Meta)) -> Result<()> {
        let _lock = self.begin_write()?;
        if let Some(m) = self.index.get_mut(id) {
            // Where it is follows from the file, not from here.
            let (rel, folder, parent, markdown, name, path, kind) = (
                m.rel.clone(),
                m.folder.clone(),
                m.parent.clone(),
                m.markdown,
                m.name.clone(),
                m.path.clone(),
                m.kind,
            );
            f(m);
            (
                m.rel, m.folder, m.parent, m.markdown, m.name, m.path, m.kind,
            ) = (rel, folder, parent, markdown, name, path, kind);
        }
        self.save_index()
    }

    pub fn set_catalogue(&mut self, id: &str, pinned: bool) -> Result<()> {
        let _lock = self.begin_write()?;
        if let Some(m) = self.index.get_mut(id) {
            m.catalogue_closed = !pinned;
        }
        self.save_index()
    }

    /// 版本历史: snapshots of one document, newest first. Listing them is
    /// opening History: the person's seen rescued texts release their M4
    /// `Overwritten` pins here (pre-sync pins keep their full window).
    pub fn versions(&self, id: &str) -> Vec<crate::versions::Version> {
        crate::versions::unpin_for_doc(&self.history_base(), id);
        crate::versions::list(&self.history_base(), id, false)
    }

    pub fn version_text(&self, id: &str, name: &str) -> Result<String> {
        crate::versions::read(&self.history_base(), id, name, false)
    }

    /// The note's current on-disk text, exactly as saved (the base a pick
    /// composes against, and the `expect_current` its save checks).
    pub fn current_text(&self, id: &str) -> Result<String> {
        self.read_doc_text(id)
    }

    pub fn delete_version(&self, id: &str, name: &str) -> Result<()> {
        crate::versions::remove(&self.history_base(), id, name, false)
    }

    /// Parse a snapshot into a document, for 另存副本.
    pub fn version_document(&self, id: &str, name: &str) -> Result<Document> {
        let text = self.version_text(id, name)?;
        self.parse_version(id, name, &text)
    }

    /// A version as a document, in the format it was kept in: one from
    /// before 转换为 Markdown is still DocxXML.
    fn parse_version(&self, id: &str, name: &str, text: &str) -> Result<Document> {
        let markdown = name.ends_with(".md");
        if self.kind(id) != DocKind::Doc || markdown == self.is_markdown(id) {
            return self.parse_doc(id, text);
        }
        if markdown {
            return Ok(crate::markdown::parse_file(
                text,
                &self.markdown_title(id),
                None,
            ));
        }
        let mut doc = docxml::parse(text)?;
        if text.contains("href=") {
            self.links_to_ids(&self.abs(&self.doc_dir(id)), None, &mut doc);
        }
        Ok(doc)
    }

    /// The text a version's changes are counted on.
    fn version_body(&self, id: &str, name: Option<&str>) -> Result<String> {
        match name {
            Some(n) => self.version_text(id, n),
            None => Ok(crate::vfs::read_to_string(self.path(id))?),
        }
    }

    /// Diff a snapshot against a baseline. `None` is the document on disk
    /// now; `Some(other)` compares two snapshots. Lines are ordered by time,
    /// so `-` is always "only in the earlier version". The unchanged lines
    /// are kept, so the same list doubles as a read-only preview.
    pub fn version_diff(
        &self,
        id: &str,
        name: &str,
        baseline: Option<&str>,
    ) -> Result<Vec<crate::diff::Line>> {
        let a = self.version_body(id, Some(name))?;
        let a_ms = crate::versions::stamp(name).unwrap_or(0);
        let (b, b_ms) = match baseline {
            Some(other) => (
                self.version_body(id, Some(other))?,
                crate::versions::stamp(other).unwrap_or(0),
            ),
            None => (self.version_body(id, None)?, u64::MAX),
        };
        let (old, new) = if a_ms <= b_ms {
            (a.as_str(), b.as_str())
        } else {
            (b.as_str(), a.as_str())
        };
        Ok(crate::diff::diff(old, new, self.is_markdown(id)))
    }

    /// 命名版本: set or clear a snapshot's name.
    pub fn set_version_label(&self, id: &str, name: &str, label: Option<&str>) -> Result<()> {
        crate::versions::set_label(&self.history_base(), id, name, label, false)
    }

    /// Makes `text` the note's content, exactly. The current on-disk text
    /// becomes a snapshot first (forced, whatever the interval; a 本机文件
    /// keeps none, as on `save`), then `text` is written as given through
    /// the same atomic write `save` uses. It does not go through
    /// `save(id, &Document)`, which would write changed blocks again in
    /// standard form: every byte of `text` lands on disk, BOM, frontmatter
    /// and CRLF included. Identical text writes nothing and snapshots
    /// nothing. Returns the parsed document for the editor.
    ///
    /// Refuses with [`ChangedOnDisk`] when the on-disk text is not
    /// `expect_current` — the check behind both "the note changed on disk
    /// while picking" (nothing written, no snapshot) and a restore racing
    /// another copy. A snapshot failure is a warning, never a failed
    /// replace, as on every save; history is best-effort by design.
    ///
    /// Naming follows as on `save`: this replaces content only, and a
    /// title taken onto the file is followed by the next ordinary save
    /// (`follow_title` and the `title:` key bookkeeping mirror
    /// `write_doc_against` here so that save sees a clean baseline).
    pub fn replace_text(&mut self, id: &str, text: &str, expect_current: &str) -> Result<Document> {
        let _lock = self.begin_write()?;
        anyhow::ensure!(self.index.contains_key(id), "Note not found");
        anyhow::ensure!(self.kind(id) == DocKind::Doc, "This entry is not a note");
        let current = self.read_doc_text_or_empty(id)?;
        if current != expect_current {
            return Err(ChangedOnDisk::new("the note changed on disk").into());
        }
        let doc = self.parse_doc(id, text)?;
        if text == current {
            return Ok(doc);
        }
        if !self.index.get(id).is_some_and(Meta::local) {
            let ext = if self.is_markdown(id) { "md" } else { "xml" };
            if let Err(e) = crate::versions::snapshot(
                &self.history_base(),
                id,
                ext,
                &current,
                crate::time::now_ms(),
                self.settings().history_limit(),
                true,
            ) {
                self.warnings
                    .push(format!("Could not save version history: {e}"));
            }
        }
        self.write_file(&self.path(id), text.as_bytes())?;
        if self.is_markdown(id) {
            let key = |t: &str| match delu_md::frontmatter_key(t, "title") {
                delu_md::KeyValue::Scalar(v) => Some(v.trim().to_string()),
                _ => None,
            };
            match (key(text), key(&current)) {
                (Some(v), was) if was.as_ref() != Some(&v) => {
                    self.titled.borrow_mut().insert(id.to_string(), v);
                }
                (None, _) => {
                    self.titled.borrow_mut().remove(id);
                }
                _ => {}
            }
        }
        let widths = self
            .is_markdown(id)
            .then(|| crate::markdown::table_widths(&doc.blocks));
        let t = now();
        let m = self
            .index
            .get_mut(id)
            .ok_or_else(|| anyhow::anyhow!("Note not found"))?;
        m.modified = t;
        if let Some(w) = widths {
            m.table_widths = w;
        }
        // The file is the baseline from here, even when the index write below fails (C04-02).
        let names = (self.file_refs(id, &doc), self.front_links(id, text));
        self.parsed.written(id, names);
        self.note_file(id);
        self.loaded
            .borrow_mut()
            .insert(id.to_string(), text.to_string());
        self.written.borrow_mut().insert(id.to_string(), true);
        self.save_index()?;
        Ok(doc)
    }

    /// Restore never loses the present: the current on-disk text becomes a
    /// snapshot first. A Markdown snapshot of a Markdown note is written
    /// byte for byte through [`Store::replace_text`], so the restored file
    /// equals the snapshot (BOM, CRLF and formatting included); the
    /// caller's following `save` then finds the text already as written
    /// and only follows the title. Any other pairing (DocxXML notes, a
    /// snapshot kept in the other format) keeps the old path: snapshot the
    /// present, parse the snapshot, and let `save` write it.
    pub fn restore_version(&mut self, id: &str, name: &str) -> Result<Document> {
        let text = self.version_text(id, name)?;
        let current = self.read_doc_text_or_empty(id)?;
        if name.ends_with(".md") && self.is_markdown(id) {
            return self.replace_text(id, &text, &current);
        }
        let ext = if self.is_markdown(id) { "md" } else { "xml" };
        let _ = crate::versions::snapshot(
            &self.history_base(),
            id,
            ext,
            &current,
            crate::time::now_ms(),
            self.settings().history_limit(),
            true,
        );
        self.parse_version(id, name, &text)
    }

    /// 手动保存版本: bypass the interval, still capped by the retention limit.
    /// `false` means the text matched the newest snapshot, so nothing was
    /// written — the caller can say so instead of silently doing nothing.
    pub fn save_version_now(&self, id: &str) -> Result<bool> {
        let text = crate::vfs::read_to_string(self.path(id))?;
        let ext = if self.is_markdown(id) { "md" } else { "xml" };
        let before = self.versions(id).len();
        crate::versions::snapshot(
            &self.history_base(),
            id,
            ext,
            &text,
            crate::time::now_ms(),
            self.settings().history_limit(),
            true,
        )?;
        Ok(self.versions(id).len() > before)
    }

    pub fn settings(&self) -> Settings {
        if self.flat {
            return reread(&self.internal().join("settings.json")).unwrap_or_default();
        }
        let mut s: Settings = reread(&self.internal().join("settings.json")).unwrap_or_default();
        let local = self.read_local();
        s.window_origin = local.window_origin;
        s.window_display = local.window_display;
        s.window_size = local.window_size;
        s.quick_note_size = local.quick_note_size;
        if self.v5 {
            // The top-level folder's own (D5): in the devices' files, the latest of each.
            let m = self.merged.borrow();
            s.history_limit = m
                .get(meta::FOLDER_ITEM, "history_limit")
                .and_then(|v| v.as_u64())
                .map(|n| n as u32);
            s.trash_days = m
                .get(meta::FOLDER_ITEM, "trash_days")
                .and_then(|v| v.as_u64())
                .map(|n| n as u32);
            s.scroll_top = m
                .items
                .keys()
                .filter_map(|id| {
                    Some((
                        id.clone(),
                        serde_json::from_value(m.get(id, "scroll")?.clone()).ok()?,
                    ))
                })
                .collect();
        }
        s
    }

    pub fn save_settings(&self, s: &Settings) -> Result<()> {
        if self.flat {
            return write_atomic(
                &self.internal().join("settings.json"),
                &serde_json::to_vec_pretty(s)?,
            );
        }
        let mut local = self.read_local();
        local.window_origin = s.window_origin;
        local.window_display.clone_from(&s.window_display);
        (local.window_size, local.quick_note_size) = (s.window_size, s.quick_note_size);
        self.save_local(&local)?;
        if self.v5 {
            let was = self.settings();
            let mut changes = vec![];
            if was.history_limit != s.history_limit {
                changes.push((
                    meta::FOLDER_ITEM.to_string(),
                    "history_limit".to_string(),
                    serde_json::to_value(s.history_limit)?,
                ));
            }
            if was.trash_days != s.trash_days {
                changes.push((
                    meta::FOLDER_ITEM.to_string(),
                    "trash_days".to_string(),
                    serde_json::to_value(s.trash_days)?,
                ));
            }
            for (id, v) in &s.scroll_top {
                if was.scroll_top.get(id) != Some(v) {
                    changes.push((id.clone(), "scroll".into(), serde_json::to_value(v)?));
                }
            }
            for id in was.scroll_top.keys() {
                if !s.scroll_top.contains_key(id) {
                    changes.push((id.clone(), "scroll".into(), serde_json::Value::Null));
                }
            }
            if changes.is_empty() {
                return Ok(());
            }
            // Not inside `begin_write`: the lock is taken here, so two copies never write this device's file at once.
            let _lock = if self.batch.lock.is_some() {
                WriteLock(vec![])
            } else {
                WriteLock(self.lock_files(true)?)
            };
            meta::commit_over(
                &self.top_dir,
                &self.me,
                &self.clock,
                &mut self.merged.borrow_mut(),
                changes,
                &mut vec![],
            )?;
            return Ok(());
        }
        let shared = Settings {
            window_origin: None,
            window_display: None,
            window_size: None,
            quick_note_size: None,
            ..s.clone()
        };
        crate::vfs::create_dir_all(self.internal())?;
        write_atomic(
            &self.internal().join("settings.json"),
            &serde_json::to_vec_pretty(&shared)?,
        )
    }

    /// 阅读位置: the list offset this document was left at.
    pub fn scroll_top(&self, id: &str) -> Option<(usize, f32)> {
        if let Some(top) = self.view.borrow().scroll.get(id) {
            return *top;
        }
        let v: [f32; 2] = if self.v5 {
            serde_json::from_value(self.merged.borrow().get(id, "scroll")?.clone()).ok()?
        } else {
            self.settings().scroll_top.get(id).copied()?
        };
        Some((v[0] as usize, v[1]))
    }

    /// Remember — or, with `None`, forget — where a document was left; on
    /// disk at the next [`Self::flush_view_state`].
    pub fn remember_scroll(&self, id: &str, top: Option<(usize, f32)>) {
        self.view.borrow_mut().scroll.insert(id.to_string(), top);
    }

    /// 重命名 a document that isn't open: rewrite its title on disk and its
    /// file name; a folder's name is its folder's.
    pub fn rename(&mut self, id: &str, title: &str) -> Result<Meta> {
        self.deferred(|s| s.rename_locked(id, title))
    }

    fn rename_locked(&mut self, id: &str, title: &str) -> Result<Meta> {
        // A folder with a 正文 is renamed through it, so the two keep one name.
        if let Some(note) = self.note_of(id) {
            return self.rename(&note, title);
        }
        // An empty title renames nothing: the file and the folder keep their names.
        if title.trim().is_empty() {
            return self
                .index
                .get(id)
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("Note not found"));
        }
        // A name chosen here replaces one half-typed in the editor.
        self.drop_title_draft(id);
        let _lock = self.begin_write()?;
        let before = self.file_state(id);
        // A Markdown page keeps the whole title in its front matter when its file name cannot hold
        // it (`front_with_title`): the save writes that, and renames the file after it.
        if !self.flat
            && self.index.get(id).is_some_and(|m| {
                m.folder.is_none() && m.kind.is_doc() && m.markdown && !m.attachment()
            })
            && let Ok(mut doc) = self.load(id)
        {
            doc.title = crate::model::RichText::plain(title);
            let meta = self.save_now(id, &doc)?;
            self.record_file_change(id, before);
            return Ok(meta);
        }
        if self
            .index
            .get(id)
            .is_some_and(|m| m.folder.is_some() || m.named_by_file())
        {
            // A Markdown file or a 画板 is left as it is: only its name changes.
            self.follow_title(id, title, true)?;
            let m = self
                .index
                .get_mut(id)
                .ok_or_else(|| anyhow::anyhow!("Note not found"))?;
            m.modified = now();
            let meta = m.clone();
            self.save_index()?;
            if !meta.local() {
                self.record_file_change(id, before);
            }
            return Ok(meta);
        }
        let mut doc = self.load(id)?;
        let was = doc.title.text.trim().to_string();
        doc.title = crate::model::RichText::plain(title);
        let mut meta = self.save_now(id, &doc)?;
        // The save follows the title only as far as `list` last read it.
        let title = doc.title.text.trim();
        if was != title && !title.is_empty() {
            self.follow_title(id, title, true)?;
            meta = self.index[id].clone();
        }
        self.record_file_change(id, before);
        Ok(meta)
    }

    /// 转换为 Markdown / 转换为 Delupad 文档: the document written in the
    /// other format (as a Markdown file saves it, or as DocxXML) to a file of
    /// the same name beside it, numbered when that name is taken. It keeps
    /// its id, so its place, settings and history stay; its text before is
    /// kept as a version, and the old file goes to the 回收站 as a page of its
    /// own. A folder's 正文 (`Plan/Plan.xml`) stays DocxXML.
    pub fn convert(&mut self, id: &str, markdown: bool) -> Result<()> {
        let _lock = self.begin_write()?;
        let m = self
            .index
            .get(id)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("Note not found"))?;
        anyhow::ensure!(
            !self.flat && m.folder.is_none() && m.kind.is_doc() && !m.local() && !m.rel.is_empty(),
            "This note cannot be converted"
        );
        if m.markdown == markdown {
            return Ok(());
        }
        // A folder's 正文 is DocxXML (`subdocs::note_shape`): as Markdown it would be a page of its own.
        anyhow::ensure!(
            !(markdown && subdocs::note_shape(&m)),
            "A folder's own page cannot be converted to Markdown"
        );
        let text = self.read_doc_text(id)?;
        let doc = self.parse_doc(id, &text)?;
        let dir = parent_rel(&m.rel).to_string();
        let stem = stem_of(base_name(&m.rel)).to_string();
        let name = self.free_name(&dir, &stem, Some(DocKind::Doc.ext(markdown)), None);
        anyhow::ensure!(
            base_name(&dir) != stem || stem_of(&name) == stem,
            "A file with this name is already in the folder: {stem}.{}",
            DocKind::Doc.ext(markdown)
        );
        // A move to the new name, as a rename is: mentions, links and `[[…]]` naming its file
        // follow it there (`relocate`), and the index takes the new format from the name.
        self.relocate(&[(id.to_string(), join_rel(&dir, &name))])?;
        let body = self.serialize_doc(id, &doc, None);
        if let Err(e) = self.write_file(&self.path(id), body.as_bytes()) {
            // Back to the old name, which still holds the old text.
            let _ = self.relocate(&[(id.to_string(), m.rel.clone())]);
            return Err(e);
        }
        self.loaded.borrow_mut().remove(id);
        self.parsed.stale(id);
        let limit = self.settings().history_limit();
        if let Err(e) = crate::versions::snapshot(
            &self.history_base(),
            id,
            if m.markdown { "md" } else { "xml" },
            &text,
            crate::time::now_ms(),
            limit,
            true,
        ) {
            self.warnings
                .push(format!("Could not save version history: {e}"));
        }
        // The old file, under an id of its own, for the 回收站; its 置顶 stays with the converted page.
        // The conversion is done by now: a failure here (a full disk) is a warning, the old text
        // being in the version history above; written in one step so no half file is left (C04-03).
        let old = uuid::Uuid::new_v4().to_string();
        if let Err(e) = write_atomic(&self.abs(&m.rel), text.as_bytes()) {
            self.warnings.push(format!(
                "Could not move the pre-conversion file to Trash (it is in the version history): {e}"
            ));
            return Ok(());
        }
        self.index.insert(
            old.clone(),
            Meta {
                pinned: false,
                pin_order: None,
                pinned_at: 0,
                order: 0,
                top_order: None,
                ..m
            },
        );
        derive_tree(&mut self.index);
        if let Err(e) = self.trash_one(&old, None) {
            self.warnings.push(format!(
                "Could not move the pre-conversion file to Trash (it is in the version history): {e}"
            ));
        }
        Ok(())
    }

    /// Note that `id` was just opened (this computer only); on disk at the
    /// next [`Self::flush_view_state`] or with any other write of the index.
    pub fn touch(&mut self, id: &str) -> Option<Meta> {
        let m = self.index.get_mut(id)?;
        let was = m.clone();
        m.opened = now();
        let m = m.clone();
        self.view.get_mut().opened.insert(id.to_string(), m.opened);
        // Reading the disk again would give this time back too (`begin_write` lays the pending
        // times on what it read): memory is still what the disk says, and the next write reads
        // nothing (it read every device's file again, 25-85 ms for 15,000 notes, on every open).
        if let Some(s) = self.synced.get_mut().as_mut()
            && s.index.get(id) == Some(&was)
        {
            s.index.insert(id.to_string(), m.clone());
        }
        Some(m)
    }

    /// 移动到: put `id` in folder `parent` (`None` = top level of 我的文档库), as its last child.
    pub fn set_parent(&mut self, id: &str, parent: Option<&str>) -> Result<Meta> {
        self.move_in_tree(id, parent, None)?;
        Ok(self.index[id].clone())
    }

    /// 置顶 on or off; on, placed by when (`Meta::pinned_at`), as a pin from before 置顶 had an order.
    pub fn set_pinned(&mut self, id: &str, pinned: bool) -> Result<()> {
        self.set_pin(id, pinned.then_some(None))
    }

    /// 置顶 `id` at `pin` (`Some(key)`: its `pin_order`, `Some(None)`: none, placed by when),
    /// or off (`None`), in one write. A pin's place alone changes the same way.
    pub fn set_pin(&mut self, id: &str, pin: Option<Option<String>>) -> Result<()> {
        let _lock = self.begin_write()?;
        if let Some(m) = self.index.get_mut(id) {
            // its stamp, give or take the write (`date_pins` reads that back); a place alone keeps it
            if pin.is_none() {
                m.pinned_at = 0
            } else if !m.pinned {
                m.pinned_at = meta::now_ms()
            }
            m.pinned = pin.is_some();
            m.pin_order = pin.flatten();
        }
        self.save_index()
    }
}

#[cfg(test)]
thread_local! {
    /// Disk existence checks performed by `index_has`; compiled only in tests,
    /// to keep imports O(N) instead of O(N × library) (#216). Per thread:
    /// tests run in parallel and each counts only its own lookups.
    pub(crate) static DISK_LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Atomic writes synced to the disk (each one or two full syncs).
    pub(crate) static SYNCED_WRITES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Run by the next atomic write after its temp file is synced, just
    /// before the rename (audit H2's outside-change race, without sleeps).
    pub(crate) static BEFORE_RENAME: std::cell::RefCell<Option<Box<dyn FnOnce(&std::path::Path)>>> =
        const { std::cell::RefCell::new(None) };
    /// Documents `list` read and parsed (not taken from its cache).
    pub(crate) static DOC_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Run by the next `list` between walking the folders and taking the lock: a write made
    /// meanwhile, however fast or slow the machine is.
    pub(crate) static AFTER_WALK: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
    /// Times `load_meta` took the device files in again.
    pub(crate) static META_LOADS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Run at each step of a move (`step`): a test acts there as another window or program would,
    /// however fast or slow the machine is.
    pub(crate) static STEP: std::cell::RefCell<Option<Box<dyn FnMut(&str)>>> =
        const { std::cell::RefCell::new(None) };
    /// The random test of the second review leaves the check of the held index out.
    pub(crate) static NO_HELD_CHECK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Each write of a move names itself here first (`docs/spec/note-move.md`). Tests act at a step
/// (`STEP`); the app does nothing.
pub(crate) fn step(_name: &str) {
    #[cfg(test)]
    {
        // Taken out while it runs: it may itself move something.
        if let Some(mut f) = STEP.with(|h| h.borrow_mut().take()) {
            f(_name);
            STEP.with(|h| {
                h.borrow_mut().get_or_insert(f);
            });
        }
    }
}

#[cfg(not(test))]
mod tests {
    thread_local!(pub static STAY_4: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
    thread_local!(pub static STAY_5: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
}

#[cfg(test)]
mod tests {
    use super::*;

    // Libraries opened while set stay FORMAT 4, as in a synced folder.
    thread_local!(pub static STAY_4: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
    // … and FORMAT 5.
    thread_local!(pub static STAY_5: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });

    #[test]
    fn someone_new_gets_delupad_notes_and_earlier_defaults_stay_the_default() {
        assert_eq!(DEFAULT_PARENT_NAME, "Delupad");
        assert_eq!(DEFAULT_NAME, "notes", "the folder inside the parent");
        assert_eq!(
            OLD_DEFAULT_NAME,
            concat!("Delu ", "Pad"),
            "the pre-rename default folder keeps its name on disk"
        );
        let docs = crate::test_dir::test_dir("fdl-test-docs");
        let home = docs.join("Delupad").join("notes");
        assert_eq!(Store::default_in(&docs), home, "a new install");
        // A stranger's folder at the default path is never silently adopted or written into.
        crate::vfs::create_dir_all(&home).unwrap();
        assert_eq!(
            Store::default_in(&docs),
            docs.join("Delupad").join("notes 2"),
            "someone else's notes folder: the next free name"
        );
        crate::vfs::create_dir_all(docs.join("Delupad").join("notes 2")).unwrap();
        assert_eq!(
            Store::default_in(&docs),
            docs.join("Delupad").join("notes 3"),
            "and the next"
        );
        // Ours (has .delu/) is the library.
        crate::vfs::create_dir_all(home.join(INTERNAL)).unwrap();
        crate::vfs::write(home.join(INTERNAL).join("format.json"), b"{}").unwrap();
        assert_eq!(
            Store::default_in(&docs),
            home,
            "our notes folder is the library"
        );
        // The previous default, when it is a library, stays the default.
        let prev = docs.join(PREV_DEFAULT_NAME);
        crate::vfs::create_dir_all(prev.join(INTERNAL)).unwrap();
        crate::vfs::write(prev.join(INTERNAL).join("format.json"), b"{}").unwrap();
        assert_eq!(
            Store::default_in(&docs),
            prev,
            "an existing library under the previous name, nothing doubled"
        );
        // A folder under the older name that is not a library is just as unadopted.
        crate::vfs::create_dir_all(docs.join(OLD_DEFAULT_NAME)).unwrap();
        assert_eq!(
            Store::default_in(&docs),
            prev,
            "a stranger folder under the older name does not become the default"
        );
        crate::vfs::create_dir_all(docs.join(OLD_DEFAULT_NAME).join(INTERNAL)).unwrap();
        crate::vfs::write(
            docs.join(OLD_DEFAULT_NAME)
                .join(INTERNAL)
                .join("format.json"),
            b"{}",
        )
        .unwrap();
        assert_eq!(
            Store::default_in(&docs),
            docs.join(OLD_DEFAULT_NAME),
            "both there: the old one, nothing doubled"
        );
        let elsewhere = docs.join("Elsewhere");
        assert_eq!(
            Store::chosen(Some(elsewhere.clone()), || Store::default_in(&docs)),
            elsewhere,
            "library.json's place, whatever is in Documents"
        );
        assert_eq!(
            Store::chosen(Some("relative".into()), || Store::default_in(&docs)),
            docs.join(OLD_DEFAULT_NAME),
            "a pointer that isn't a place: the default"
        );
        // Earlier builds read only library.json and look in the old default without it: anywhere else is written down.
        assert!(Store::needs_no_pointer(&docs.join(OLD_DEFAULT_NAME), &docs));
        assert!(
            !Store::needs_no_pointer(&prev, &docs)
                && !Store::needs_no_pointer(&home, &docs)
                && !Store::needs_no_pointer(&elsewhere, &docs)
        );
        // Choosing another place: the same next-free rule inside the chosen parent.
        let chosen = docs.join("Chosen");
        assert_eq!(Store::notes_in(&chosen), chosen.join("notes"));
        crate::vfs::create_dir_all(chosen.join("notes")).unwrap();
        assert_eq!(Store::notes_in(&chosen), chosen.join("notes 2"));
        // The parent name itself taken by a file: the next free parent holds the notes.
        let docs2 = crate::test_dir::test_dir("fdl-test-docs2");
        crate::vfs::write(docs2.join("Delupad"), b"a file").unwrap();
        assert_eq!(
            Store::default_in(&docs2),
            docs2.join("Delupad 2").join("notes")
        );
    }

    /// Permissions remembered and put back on drop, panic included. Declare
    /// it before freezing anything, so a failed assert cannot leave a test
    /// library read-only behind: `Lib`'s removal then fails silently and
    /// the folder stays in the shared temp dir.
    struct PermGuard {
        saved: Vec<(std::path::PathBuf, std::fs::Permissions)>,
    }

    impl PermGuard {
        fn new() -> Self {
            Self { saved: Vec::new() }
        }

        /// Remember `path`'s permissions, then set `mode` (unix).
        #[cfg(unix)]
        fn freeze(&mut self, path: &std::path::Path, mode: u32) {
            use std::os::unix::fs::PermissionsExt;
            if let Ok(meta) = std::fs::metadata(path) {
                self.saved.push((path.to_path_buf(), meta.permissions()));
            }
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
                .expect("the freeze lands");
        }

        /// Put everything back now (a mid-test thaw); drop then has nothing left.
        fn thaw(&mut self) {
            for (path, perms) in self.saved.drain(..).rev() {
                let _ = std::fs::set_permissions(&path, perms);
            }
        }
    }

    impl Drop for PermGuard {
        fn drop(&mut self) {
            self.thaw();
        }
    }

    /// Owner-writable again, recursively, so a tree can be removed.
    /// Never follows a link: a symlinked entry is left alone entirely
    /// (its target may be outside the test tree; `remove_dir_all` takes
    /// the link itself without following).
    fn make_removable(dir: &std::path::Path) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let Ok(meta) = std::fs::symlink_metadata(dir) else {
                return;
            };
            if meta.file_type().is_symlink() {
                return;
            }
            let add = if meta.is_dir() { 0o700 } else { 0o200 };
            let _ = std::fs::set_permissions(
                dir,
                std::fs::Permissions::from_mode(meta.permissions().mode() | add),
            );
            if meta.is_dir()
                && let Ok(entries) = std::fs::read_dir(dir)
            {
                for entry in entries.flatten() {
                    make_removable(&entry.path());
                }
            }
        }
        #[cfg(not(unix))]
        let _ = dir;
    }

    /// A library in a fresh temporary folder, removed on drop.
    struct Lib(PathBuf);

    impl Lib {
        fn new(name: &str) -> Self {
            // one level down: a test may put things beside the library
            Lib(crate::test_dir::test_dir(&format!("fdl-test-{name}")).join("lib"))
        }
        fn open(&self) -> Store {
            Store::open_at(self.0.clone()).unwrap()
        }
        /// What every device's file says, by path.
        fn index(&self) -> DiskIndex {
            meta::load(&self.0, &device().id, &mut vec![]).disk_index()
        }
        /// Device `d`'s file holding `item`: its shard, or its whole file before shards.
        fn dev_file(&self, d: &str, item: &str) -> PathBuf {
            let own = meta::dir(&self.0).join(d);
            if own.fs_is_dir() {
                own.join(format!("{:02x}.json", meta::shard_of(item)))
            } else {
                meta::dir(&self.0).join(format!("{d}.json"))
            }
        }
        /// Device `d`'s files as one: `{"items": …}` from its shards, or its whole file.
        fn dev_items(&self, d: &str) -> serde_json::Value {
            let own = meta::dir(&self.0).join(d);
            if !own.fs_is_dir() {
                return reread(&meta::dir(&self.0).join(format!("{d}.json")))
                    .unwrap_or(serde_json::json!({}));
            }
            let mut items = serde_json::Map::new();
            for e in crate::vfs::read_dir(&own).unwrap().flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if name == "device.json" || !name.ends_with(".json") {
                    continue;
                }
                let v: serde_json::Value = reread(&e.path()).unwrap();
                items.extend(v["items"].as_object().cloned().unwrap_or_default());
            }
            serde_json::json!({ "items": items })
        }
        /// `dev_items` as the files print it.
        fn dev_text(&self, d: &str) -> String {
            serde_json::to_string_pretty(&self.dev_items(d)).unwrap()
        }
        /// This device's files as one (`dev_text`).
        fn meta_text(&self) -> String {
            self.dev_text(&device().id)
        }
        /// Moved to the new layout, then opened.
        fn migrated(&self) -> Store {
            Store::migrate(&self.0).unwrap();
            self.open()
        }
    }

    impl Drop for Lib {
        fn drop(&mut self) {
            make_removable(&self.0);
            let _ = crate::vfs::remove_dir_all(&self.0);
            let _ =
                crate::vfs::remove_file(super::parsed_cache_path(&self.0, &library_key(&self.0)));
        }
    }

    fn doc(title: &str) -> Document {
        Document {
            title: crate::model::RichText::plain(title),
            ..Default::default()
        }
    }

    /// Every durable write ends in a flush of its file and then of its folder (`sync_file`). With
    /// `test-no-flush` the drive is not asked, but each flush is still counted, so a flush taken out of
    /// the write path fails here, and a mutant that removes it does not survive.
    #[cfg(unix)]
    #[test]
    fn a_durable_write_flushes_its_file_and_then_its_folder() {
        let lib = Lib::new("flush-count");
        std::fs::create_dir_all(&lib.0).unwrap();
        let p = lib.0.join("a.md");
        crate::flush::reset_calls();
        write_atomic(&p, b"one").unwrap();
        assert_eq!(crate::flush::calls(), (2, 0), "the file, then its folder");
        // The batch's way: the folder is left to the caller, which syncs it once.
        write_atomic_with(&p, b"two", false, Flush::Full, None).unwrap();
        assert_eq!(crate::flush::calls(), (3, 0), "the file only");
        // A metadata shard is ordered, not flushed.
        write_atomic_with(&p, b"three", false, Flush::Ordered, None).unwrap();
        assert_eq!(crate::flush::calls(), (3, 1), "ordered: before its rename");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "three");
        let _ = std::fs::remove_dir_all(&lib.0);
    }

    /// The flush is skipped in tests, so one test per write path takes `flush::real` and runs the real
    /// calls (F_FULLFSYNC, F_BARRIERFSYNC, a folder opened and flushed): a library written and read back,
    /// a batch that flushes each folder before its index, and the private-file writer.
    #[test]
    fn the_real_flush_reaches_the_drive_on_every_write_path() {
        let _drive = crate::flush::real();
        let lib = Lib::new("flush-real");
        let mut s = lib.open();
        crate::flush::reset_calls();
        let ids = s
            .batch(|s| {
                (0..3)
                    .map(|i| s.create_from(&doc(&format!("页 {i}"))).unwrap())
                    .collect::<Vec<_>>()
            })
            .unwrap();
        s.save(&ids[0], &doc("改过")).unwrap();
        s.rename(&ids[1], "新名").unwrap();
        let (full, ordered) = crate::flush::calls();
        assert!(full > 0 && ordered > 0, "full {full}, ordered {ordered}");
        let private = lib.0.join("private.json");
        crate::vfs::write_private(&private, "{}").unwrap();
        assert_eq!(crate::vfs::read_to_string(&private).unwrap(), "{}");
        drop(s);
        let mut titles: Vec<String> = lib.open().list().into_iter().map(|e| e.title).collect();
        titles.sort();
        assert_eq!(titles, ["改过", "新名", "页 2"]);
        let _ = std::fs::remove_dir_all(&lib.0);
    }

    /// The window saves a page through a copy of the library made for it (`save_writer`), which takes the
    /// device files in under the lock at each save. A save that changes nothing, as an idle autosave of
    /// an untouched note does, needs none of that: it reads no shard and writes nothing, and the library
    /// that takes the copy back is as it was.
    #[test]
    fn a_save_that_changes_nothing_reads_no_shard() {
        const NOTES: usize = 150;
        let lib = Lib::new("no-op-save");
        std::fs::create_dir_all(&lib.0).unwrap();
        for i in 0..NOTES {
            std::fs::write(
                lib.0.join(format!("Note {i}.md")),
                format!("# Note {i}\n\nBody {i}.\n"),
            )
            .unwrap();
        }
        let mut s = lib.open();
        let id = s
            .list()
            .into_iter()
            .find(|e| e.meta.rel == "Note 7.md")
            .unwrap()
            .id;
        let d = s.load_for_edit(&id, false).unwrap();
        let file = s.file_path(&id).unwrap();
        let bytes = std::fs::read(&file).unwrap();
        let shard_reads = || meta::SHARD_READS.with(|n| n.get());
        let modified = |s: &mut Store| {
            s.list()
                .into_iter()
                .find(|e| e.id == id)
                .unwrap()
                .meta
                .modified
        };
        let before = modified(&mut s);

        let mut took = vec![];
        let mut read = 0;
        for _ in 0..5 {
            let n = s.writes();
            let mut w = s.save_writer(&id);
            let reads = shard_reads();
            let t = std::time::Instant::now();
            let m = w.save_editor(&id, &d).unwrap();
            took.push(t.elapsed());
            read += shard_reads() - reads;
            assert!(m.modified >= before);
            s.adopt_saved(n, &id, w);
        }
        took.sort();
        eprintln!(
            "NUMBERS no_op_save_in_{NOTES}_notes={:?} shard_reads_per_save={}",
            took[took.len() / 2],
            read / 5
        );
        assert_eq!(read, 0, "a save that changes nothing reads no shard");
        assert_eq!(
            std::fs::read(&file).unwrap(),
            bytes,
            "the file is as it was"
        );
        // The library that took the copies back is whole.
        assert_eq!(s.list().len(), NOTES);
        assert!(modified(&mut s) >= before);

        // The control, so the counter counts: a save that renames the note takes the device files in.
        let n = s.writes();
        let mut w = s.save_writer(&id);
        let mut renamed = d.clone();
        renamed.title = crate::model::RichText::plain("Seven");
        let reads = shard_reads();
        w.save_editor(&id, &renamed).unwrap();
        assert!(
            shard_reads() > reads,
            "a save that renames reads the device files"
        );
        s.adopt_saved(n, &id, w);
        assert_eq!(s.list().len(), NOTES);
    }

    /// #216: importing N files must stay O(N) disk checks — the per-file
    /// drop used to stat every entry of the library through `move_in_tree`.
    #[test]
    fn importing_files_does_not_walk_the_library() {
        let lib = Lib::new("import-walk");
        let mut store = lib.open();
        let folder = store.create_folder("imported", None).unwrap();
        for _ in 0..30 {
            store.create_from(&doc("background")).unwrap();
        }
        DISK_LOOKUPS.with(|n| n.set(0));
        for _ in 0..10 {
            let id = store.create_from(&doc("page")).unwrap();
            store.set_parent(&id, Some(&folder)).unwrap();
        }
        let looked = DISK_LOOKUPS.with(|n| n.get());
        assert!(
            looked <= 20,
            "10 imports made {looked} disk checks, not O(N)"
        );
    }

    fn doc_with(title: &str, body: &str) -> Document {
        let mut d = doc(title);
        d.blocks.push(crate::model::Block::text(body));
        d
    }

    /// A quick note's subfolder: the folders along the path are found by name, made where missing.
    #[test]
    fn folder_at_finds_or_makes_the_path() {
        let lib = Lib::new("folder-at");
        let mut s = lib.open();
        assert_eq!(s.folder_at(None, &[]).unwrap(), None);
        let inbox = s.create_folder("Inbox", None).unwrap();
        let quick = s.folder_at(None, &["Inbox", "Quick"]).unwrap().unwrap();
        assert_eq!(s.index[&quick].parent.as_deref(), Some(inbox.as_str()));
        assert!(lib.0.join("Inbox/Quick").is_dir());
        // The second time nothing new is made.
        let folders = s.index.values().filter(|m| m.folder.is_some()).count();
        assert_eq!(
            s.folder_at(None, &["Inbox", "Quick"]).unwrap().as_deref(),
            Some(quick.as_str())
        );
        assert_eq!(
            s.folder_at(Some(&inbox), &["Quick"]).unwrap().as_deref(),
            Some(quick.as_str())
        );
        assert_eq!(
            s.index.values().filter(|m| m.folder.is_some()).count(),
            folders
        );
        // A name a file cannot hold is found again under its file name.
        let odd = s.folder_at(None, &["a:b"]).unwrap();
        assert_eq!(s.folder_at(None, &["a:b"]).unwrap(), odd);
    }

    /// 自动排序's new pages leave the hand order alone: switching back to
    /// 手动排序 shows what the user arranged, not what sorting touched.
    #[test]
    fn automatic_sort_new_page_keeps_the_hand_order() {
        let lib = Lib::new("sort-hand-order");
        let mut s = lib.open();
        let folder = s.create_folder("项目", None).unwrap();
        // 手动排序 is the default: pages made in a folder arrive numbered.
        s.create_from_in(&doc("a"), Some(&folder)).unwrap();
        s.create_from_in(&doc("b"), Some(&folder)).unwrap();
        let hand = |s: &mut Store| {
            s.list()
                .into_iter()
                .filter(|e| e.meta.parent.as_deref() == Some(folder.as_str()))
                .map(|e| (e.id, e.meta.order))
                .collect::<Vec<_>>()
        };
        let before = hand(&mut s);
        assert_eq!(before.len(), 2);
        assert!(before.iter().all(|(_, order)| *order > 0));
        // 自动排序: the new page stays unplaced and its siblings keep their numbers.
        s.set_place_by_hand(false);
        let new = s.create_from_in(&doc("c"), Some(&folder)).unwrap();
        let after = hand(&mut s);
        let untouched = after
            .iter()
            .filter(|(id, _)| *id != new)
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(untouched, before);
        assert_eq!(after.iter().find(|(id, _)| *id == new).unwrap().1, 0);
    }

    #[test]
    fn switching_documents_writes_view_state_later() {
        let lib = Lib::new("view-state");
        let mut s = lib.open();
        let id = s.create_from(&doc_with("one", "alpha")).unwrap();
        s.index.get_mut(&id).unwrap().opened = 1;
        s.save_index().unwrap();
        let opened_on_disk = || {
            lib.open()
                .list()
                .into_iter()
                .find(|e| e.id == id)
                .unwrap()
                .meta
                .opened
        };
        // #324: 最近打开 and 阅读位置 stay in memory while documents are switched …
        s.touch(&id);
        s.remember_scroll(&id, Some((3, 12.)));
        assert_eq!(opened_on_disk(), 1);
        assert_eq!(lib.open().scroll_top(&id), None);
        assert_eq!(s.scroll_top(&id), Some((3, 12.)));
        // … survive the index being re-read for another write …
        assert!(s.list().iter().find(|e| e.id == id).unwrap().meta.opened > 1);
        // … and reach the disk when flushed, or when the store goes away.
        s.flush_view_state().unwrap();
        assert!(opened_on_disk() > 1);
        assert_eq!(lib.open().scroll_top(&id), Some((3, 12.)));
        s.remember_scroll(&id, None);
        drop(s);
        assert_eq!(lib.open().scroll_top(&id), None);
    }

    #[test]
    fn saves_keep_previous_versions_and_follow_the_trash() {
        let lib = Lib::new("versions");
        let mut s = lib.open();
        let id = s.create_from(&doc_with("first", "alpha")).unwrap();
        s.load_for_edit(&id, false).unwrap();
        s.save(&id, &doc_with("second", "beta")).unwrap();
        assert_eq!(s.versions(&id).len(), 1);
        // Snapshots stay in `.delu/library/`: never a folder in the sidebar or the Finder,
        // and still found after the retitle renamed the file.
        assert!(
            lib.0
                .join(".delu/library")
                .join("history")
                .join(&id)
                .fs_is_dir()
        );
        assert_eq!(
            s.list().iter().map(|e| e.id.clone()).collect::<Vec<_>>(),
            std::slice::from_ref(&id)
        );
        let name = s.versions(&id)[0].name.clone();
        assert_eq!(
            s.version_text(&id, &name).unwrap(),
            docxml::serialize(&doc_with("first", "alpha"))
        );
        // Saving identical content again must not create another file.
        s.save(&id, &doc_with("second", "beta")).unwrap();
        assert_eq!(s.versions(&id).len(), 1);
        // The diff compares the reader's text, not the XML tags.
        let d = s.version_diff(&id, &name, None).unwrap();
        assert!(
            d.iter()
                .any(|l| l.text == "alpha" && l.kind == crate::diff::Kind::Removed)
        );
        assert!(
            d.iter()
                .any(|l| l.text == "beta" && l.kind == crate::diff::Kind::Added)
        );
        // Two snapshots compare directly, always in time order: the older
        // text is removed, the newer one added, whichever was picked first.
        s.save_version_now(&id).unwrap();
        let v = s.versions(&id);
        assert_eq!(v.len(), 2);
        // The same text again reports "nothing written" instead of piling up.
        assert!(!s.save_version_now(&id).unwrap());
        assert_eq!(s.versions(&id).len(), 2);
        let d = s.version_diff(&id, &v[0].name, Some(&v[1].name)).unwrap();
        assert!(
            d.iter()
                .any(|l| l.text == "alpha" && l.kind == crate::diff::Kind::Removed)
        );
        assert!(
            d.iter()
                .any(|l| l.text == "beta" && l.kind == crate::diff::Kind::Added)
        );
        let d = s.version_diff(&id, &v[1].name, Some(&v[0].name)).unwrap();
        assert!(
            d.iter()
                .any(|l| l.text == "alpha" && l.kind == crate::diff::Kind::Removed)
        );
        assert!(
            d.iter()
                .any(|l| l.text == "beta" && l.kind == crate::diff::Kind::Added)
        );
        // Restoring first leaves a snapshot of the present.
        let restored = s.restore_version(&id, &name).unwrap();
        assert_eq!(restored.title.text, "first");
        s.save(&id, &restored).unwrap();
        assert!(s.versions(&id).len() >= 2);
        s.delete(&id, None).unwrap();
        assert!(s.versions(&id).is_empty());
        assert!(
            lib.0
                .join(".delu/library")
                .join("history-trash")
                .join(&id)
                .fs_is_dir()
        );
        s.restore(&id).unwrap();
        assert!(!s.versions(&id).is_empty());
        s.delete(&id, None).unwrap();
        s.purge(&id).unwrap();
    }

    #[test]
    fn replace_text_writes_exactly_and_snapshots_what_it_replaces() {
        let lib = Lib::new("replace-text");
        let mut s = lib.open();
        let d = crate::markdown::parse_file("Hello *there*\n", "Note", None);
        let id = s.create_markdown(&d, "---\na: 1\n---\n").unwrap();
        let file = lib.0.join("Note.md");
        let before = crate::vfs::read_to_string(&file).unwrap();
        // BOM, CRLF and trailing spaces: bytes a document save would normalise.
        let picked = "\u{feff}---\r\na: 1\r\n---\r\nHello **there**   \r\n\r\n- [ ] task\r\n";
        let doc = s.replace_text(&id, picked, &before).unwrap();
        assert_eq!(doc.title.text, "Note");
        assert_eq!(crate::vfs::read_to_string(&file).unwrap(), picked);
        let versions = s.versions(&id);
        assert_eq!(versions.len(), 1);
        assert_eq!(s.version_text(&id, &versions[0].name).unwrap(), before);
        // Identical text writes nothing and adds no snapshot.
        s.replace_text(&id, picked, picked).unwrap();
        assert_eq!(s.versions(&id).len(), 1);
        assert_eq!(crate::vfs::read_to_string(&file).unwrap(), picked);
        // The version limit still prunes.
        let mut settings = s.settings();
        settings.set_history_limit(2);
        s.save_settings(&settings).unwrap();
        let mut current = picked.to_string();
        for next in ["Next one.\n", "Next two.\n", "Next three.\n"] {
            s.replace_text(&id, next, &current).unwrap();
            current = next.to_string();
        }
        let versions = s.versions(&id);
        assert_eq!(versions.len(), 2);
        assert_eq!(
            s.version_text(&id, &versions[0].name).unwrap(),
            "Next two.\n"
        );
    }

    #[test]
    fn replace_text_refuses_when_the_note_changed_on_disk() {
        let lib = Lib::new("replace-text-changed");
        let mut s = lib.open();
        let d = crate::markdown::parse_file("Body.\n", "Note", None);
        let id = s.create_markdown(&d, "").unwrap();
        let file = lib.0.join("Note.md");
        let picked_against = crate::vfs::read_to_string(&file).unwrap();
        // Another app edits the note while the picks are open.
        std::fs::write(&file, "Edited elsewhere.\n").unwrap();
        let err = s
            .replace_text(&id, "Picked.\n", &picked_against)
            .unwrap_err();
        assert!(
            err.downcast_ref::<ChangedOnDisk>().is_some(),
            "refusal is ChangedOnDisk: {err:?}"
        );
        assert_eq!(
            crate::vfs::read_to_string(&file).unwrap(),
            "Edited elsewhere.\n"
        );
        assert!(s.versions(&id).is_empty(), "nothing written, no snapshot");
    }

    /// H1 (data-safety audit probe P1): a Markdown editor save must not silently
    /// write over a change another program made while the note was open.
    #[test]
    fn markdown_editor_save_refuses_an_outside_change() {
        let lib = Lib::new("editor-outside-refused");
        let mut s = lib.open();
        let d = crate::markdown::parse_file("Base line.\n", "Note", None);
        let id = s.create_markdown(&d, "").unwrap();
        let file = lib.0.join("Note.md");
        let base = crate::vfs::read_to_string(&file).unwrap();
        s.load_for_edit(&id, false).unwrap();
        let outside = base.replace("Base line.", "External edit by another app.");
        crate::vfs::write(&file, &outside).unwrap();
        let editor = crate::markdown::parse_file("Locally typed.\n", "Note", None);
        let err = s.save_editor(&id, &editor).unwrap_err();
        assert!(
            err.downcast_ref::<ChangedOnDisk>().is_some(),
            "refusal is ChangedOnDisk: {err:?}"
        );
        assert_eq!(crate::vfs::read_to_string(&file).unwrap(), outside);
    }

    /// H2 (review): an outside change that lands while the save serializes
    /// (after the baseline check, before the rename) is refused at the
    /// rename and its bytes stay. The `BEFORE_RENAME` hook lands the outside
    /// write deterministically in that window — no sleeps.
    #[test]
    fn outside_change_during_serialize_is_refused_at_the_rename() {
        let lib = Lib::new("editor-race-refused");
        let mut s = lib.open();
        let d = crate::markdown::parse_file("Base line.\n\nSecond line.\n", "Note", None);
        let id = s.create_markdown(&d, "").unwrap();
        let file = lib.0.join("Note.md");
        let base = crate::vfs::read_to_string(&file).unwrap();
        s.load_for_edit(&id, false).unwrap();
        let outside = base.replace("Base line.", "External edit mid-save.");
        let target = file.clone();
        let arm = |target: std::path::PathBuf, outside: String| {
            BEFORE_RENAME.with(|h| {
                *h.borrow_mut() = Some(Box::new(move |path: &std::path::Path| {
                    if path != target {
                        // An earlier atomic write of this save (the version
                        // snapshot): re-arm for the note write itself.
                        let target2 = target.clone();
                        let outside2 = outside.clone();
                        BEFORE_RENAME.with(|h2| {
                            *h2.borrow_mut() = Some(Box::new(move |p: &std::path::Path| {
                                if p == target2 {
                                    crate::vfs::write(p, &outside2).unwrap();
                                }
                            }));
                        });
                        return;
                    }
                    crate::vfs::write(path, &outside).unwrap();
                }));
            });
        };
        arm(target, outside.clone());
        let editor = crate::markdown::parse_file("Locally typed.\n\nSecond line.\n", "Note", None);
        let err = s.save_editor(&id, &editor).unwrap_err();
        assert!(
            err.downcast_ref::<ChangedOnDisk>().is_some(),
            "refusal is ChangedOnDisk: {err:?}"
        );
        assert!(
            err.to_string().contains("while it was saving"),
            "the mid-save race is named: {err}"
        );
        assert_eq!(crate::vfs::read_to_string(&file).unwrap(), outside);
    }

    /// H3 (review): the refusal itself is pinned — the save errors with the
    /// refusal message, the file's bytes and modification time are
    /// unchanged, the merge path (`editor_text`) reports the refusal as
    /// itself, and the editor's words survive as a kept version. Removing
    /// the bail in `write_doc_against` fails this test.
    #[test]
    fn refused_serialize_keeps_file_time_and_editor_words() {
        let lib = Lib::new("editor-refusal-pinned");
        let mut s = lib.open();
        let d = crate::markdown::parse_file("Base line.\n", "Note", None);
        let id = s.create_markdown(&d, "").unwrap();
        let file = lib.0.join("Note.md");
        let base = crate::vfs::read_to_string(&file).unwrap();
        let mtime0 = crate::vfs::metadata(&file)
            .and_then(|m| m.modified())
            .unwrap();
        s.load_for_edit(&id, false).unwrap();
        let editor = crate::markdown::parse_file("Edited words here.\n", "Note", None);
        crate::markdown::FORCE_REFUSAL.with(|f| f.set(true));
        let merge_err = s.editor_text(&id, &editor).unwrap_err();
        assert!(
            merge_err.to_string().contains("could not save this note"),
            "merge path names the refusal: {merge_err}"
        );
        let err = s.save_editor(&id, &editor).unwrap_err();
        crate::markdown::FORCE_REFUSAL.with(|f| f.set(false));
        assert!(
            err.to_string().contains("could not save this note"),
            "refusal message shown: {err}"
        );
        assert_eq!(crate::vfs::read_to_string(&file).unwrap(), base);
        assert_eq!(
            crate::vfs::metadata(&file)
                .and_then(|m| m.modified())
                .unwrap(),
            mtime0,
            "a refused save does not touch the file's time"
        );
        // The editor's words are kept recoverable.
        s.keep_unsaved(&id, &editor);
        let vs = s.versions(&id);
        assert!(!vs.is_empty(), "a version keeps the refused edit");
        assert!(
            vs.iter().any(|v| s
                .version_text(&id, &v.name)
                .is_ok_and(|t| t.contains("Edited words here"))),
            "a kept version holds the editor's words"
        );
    }

    /// H1: with no local edits the save still refuses; the caller reloads or
    /// merges instead of writing the loaded text back over the outside change.
    #[test]
    fn markdown_editor_save_of_unedited_text_refuses_an_outside_change() {
        let lib = Lib::new("editor-clean-outside");
        let mut s = lib.open();
        let d = crate::markdown::parse_file("Base line.\n", "Note", None);
        let id = s.create_markdown(&d, "").unwrap();
        let file = lib.0.join("Note.md");
        let base = crate::vfs::read_to_string(&file).unwrap();
        let loaded = s.load_for_edit(&id, false).unwrap();
        let outside = base.replace("Base line.", "External edit by another app.");
        crate::vfs::write(&file, &outside).unwrap();
        let err = s.save_editor(&id, &loaded).unwrap_err();
        assert!(
            err.downcast_ref::<ChangedOnDisk>().is_some(),
            "refusal is ChangedOnDisk: {err:?}"
        );
        assert_eq!(crate::vfs::read_to_string(&file).unwrap(), outside);
    }

    /// H1: the merge a refused editor save hands to the caller lands whole, the
    /// outside text and the editor's text are both in History first, and a merge
    /// computed against a disk that has since moved on is refused.
    #[test]
    fn adopt_merged_writes_the_merge_and_keeps_both_sides() {
        let lib = Lib::new("editor-adopt-merged");
        let mut s = lib.open();
        let d = crate::markdown::parse_file("First line.\n\nSecond line.\n", "Note", None);
        let id = s.create_markdown(&d, "").unwrap();
        let file = lib.0.join("Note.md");
        let base = crate::vfs::read_to_string(&file).unwrap();
        s.load_for_edit(&id, false).unwrap();
        let outside = base.replace("Second line.", "Second, edited outside.");
        crate::vfs::write(&file, &outside).unwrap();
        let editor =
            crate::markdown::parse_file("First line, edited here.\n\nSecond line.\n", "Note", None);
        assert!(s.save_editor(&id, &editor).is_err());
        let ours = s.editor_text(&id, &editor).unwrap();
        s.keep_unsaved(&id, &editor);
        let merged = delu_sync::merge_markdown(&base, &ours, &outside, ("Delupad", "outside")).text;
        s.adopt_merged(&id, &merged, &outside).unwrap();
        let landed = crate::vfs::read_to_string(&file).unwrap();
        assert!(landed.contains("First line, edited here."), "{landed}");
        assert!(landed.contains("Second, edited outside."), "{landed}");
        assert!(kept(&s, &id).contains(&outside), "{:?}", kept(&s, &id));
        assert!(kept(&s, &id).contains(&ours), "{:?}", kept(&s, &id));
        // The disk moves on again: the same merge is now stale and refused.
        let later = landed.replace("Second, edited outside.", "Second, edited later.");
        crate::vfs::write(&file, &later).unwrap();
        let err = s.adopt_merged(&id, &merged, &outside).unwrap_err();
        assert!(
            err.downcast_ref::<ChangedOnDisk>().is_some(),
            "refusal is ChangedOnDisk: {err:?}"
        );
        assert_eq!(crate::vfs::read_to_string(&file).unwrap(), later);
    }

    /// F1 (H1 review): after this library already saved the note in the
    /// session (`written` set, a snapshot just taken), adopting a merge must
    /// still keep the outside text as a forced version, and Undo (adopting
    /// the editor text back over the merge) must keep the merged text.
    /// Making the outside text the baseline turned its snapshot into a
    /// throttled interval one, skipped right after `keep_unsaved`.
    #[test]
    fn adopt_merged_keeps_the_outside_text_after_an_earlier_save() {
        let lib = Lib::new("adopt-keeps-outside");
        let mut s = lib.open();
        let d = crate::markdown::parse_file("First line.\n\nSecond line.\n", "Note", None);
        let id = s.create_markdown(&d, "").unwrap();
        let file = lib.0.join("Note.md");
        s.load_for_edit(&id, false).unwrap();
        // Save once first, inside this session.
        let typed =
            crate::markdown::parse_file("First line, typed first.\n\nSecond line.\n", "Note", None);
        s.save_editor(&id, &typed).unwrap();
        let base = crate::vfs::read_to_string(&file).unwrap();
        let outside = base.replace("Second line.", "Second, edited outside.");
        crate::vfs::write(&file, &outside).unwrap();
        let editor =
            crate::markdown::parse_file("First line, typed here.\n\nSecond line.\n", "Note", None);
        assert!(s.save_editor(&id, &editor).is_err());
        let ours = s.editor_text(&id, &editor).unwrap();
        s.keep_unsaved(&id, &editor);
        let merged = delu_sync::merge_markdown(&base, &ours, &outside, ("Delupad", "outside")).text;
        s.adopt_merged(&id, &merged, &outside).unwrap();
        assert!(
            kept(&s, &id).contains(&outside),
            "outside text kept: {:?}",
            kept(&s, &id)
        );
        // Undo: adopt the editor text back; the merged text stays in History.
        let landed = crate::vfs::read_to_string(&file).unwrap();
        s.adopt_merged(&id, &ours, &landed).unwrap();
        assert!(
            kept(&s, &id).contains(&landed),
            "merged text kept on undo: {:?}",
            kept(&s, &id)
        );
        let back = crate::vfs::read_to_string(&file).unwrap();
        assert!(back.contains("typed here."), "{back}");
        assert!(!back.contains("edited outside"), "{back}");
    }

    /// F4 (H1 review): adopt_merged returns the text actually written (the
    /// serialized merge), which a later adopt (Undo) must expect verbatim:
    /// the computed merge string is normalized by the write, so expecting
    /// it would refuse a sound Undo.
    #[test]
    fn adopt_merged_returns_the_written_text() {
        let lib = Lib::new("adopt-returns-written");
        let mut s = lib.open();
        let d = crate::markdown::parse_file("First line.\n\nSecond line.\n", "Note", None);
        let id = s.create_markdown(&d, "").unwrap();
        let file = lib.0.join("Note.md");
        let base = crate::vfs::read_to_string(&file).unwrap();
        s.load_for_edit(&id, false).unwrap();
        let outside = base.replace("Second line.", "* Second, edited outside.");
        crate::vfs::write(&file, &outside).unwrap();
        let editor =
            crate::markdown::parse_file("First line, edited here.\n\nSecond line.\n", "Note", None);
        assert!(s.save_editor(&id, &editor).is_err());
        let ours = s.editor_text(&id, &editor).unwrap();
        let merged = delu_sync::merge_markdown(&base, &ours, &outside, ("Delupad", "outside")).text;
        let (_, written) = s.adopt_merged(&id, &merged, &outside).unwrap();
        assert_eq!(written, crate::vfs::read_to_string(&file).unwrap());
        // Expecting the computed merge string refuses once the write
        // normalized it; expecting the written text lands (Undo).
        if written != merged {
            let err = s.adopt_merged(&id, &ours, &merged).unwrap_err();
            assert!(err.downcast_ref::<ChangedOnDisk>().is_some(), "{err:?}");
        }
        s.adopt_merged(&id, &ours, &written).unwrap();
        let back = crate::vfs::read_to_string(&file).unwrap();
        assert!(back.contains("edited here."), "{back}");
    }

    /// M4: the outside text a merge replaces is pinned `Overwritten`, so
    /// later saves cannot prune the only copy unseen; opening History
    /// (`versions()`) releases the pin and ordinary pruning applies again.
    #[test]
    fn overwritten_text_stays_pinned_until_history_opens() {
        let lib = Lib::new("overwritten-pinned");
        let mut s = lib.open();
        let d = crate::markdown::parse_file("First line.\n\nSecond line.\n", "Note", None);
        let id = s.create_markdown(&d, "").unwrap();
        let file = lib.0.join("Note.md");
        let base_text = crate::vfs::read_to_string(&file).unwrap();
        s.load_for_edit(&id, false).unwrap();
        let outside = base_text.replace("Second line.", "Second, edited outside.");
        crate::vfs::write(&file, &outside).unwrap();
        let editor =
            crate::markdown::parse_file("First line, edited here.\n\nSecond line.\n", "Note", None);
        assert!(s.save_editor(&id, &editor).is_err());
        let ours = s.editor_text(&id, &editor).unwrap();
        s.keep_unsaved(&id, &editor);
        let merged =
            delu_sync::merge_markdown(&base_text, &ours, &outside, ("Delupad", "outside")).text;
        s.adopt_merged(&id, &merged, &outside).unwrap();
        // Later saves push past a per-document limit of 1 with ordinary
        // (unpinned) forced snapshots, as another program saving every few
        // minutes would.
        let base = s.history_base();
        let start = crate::time::now_ms();
        for i in 0..5u64 {
            crate::versions::snapshot(&base, &id, "md", &format!("later {i}"), start + i, 1, true)
                .unwrap();
        }
        let texts: Vec<String> = crate::versions::list(&base, &id, false)
            .iter()
            .map(|v| crate::versions::read(&base, &id, &v.name, false).unwrap())
            .collect();
        assert!(
            texts.iter().any(|t| t == &outside),
            "pinned outside text survives pruning: {texts:?}"
        );
        // Opening History releases the `Overwritten` pins.
        let _ = s.versions(&id);
        for i in 5..8u64 {
            crate::versions::snapshot(&base, &id, "md", &format!("later {i}"), start + i, 1, true)
                .unwrap();
        }
        let gone = crate::versions::list(&base, &id, false)
            .iter()
            .all(|v| crate::versions::read(&base, &id, &v.name, false).unwrap() != outside);
        assert!(gone, "released pin prunes like any snapshot");
    }

    /// M5: the note is deleted elsewhere while open (the listing drops its
    /// id), then the failed save is discarded: the given-up edits are still
    /// kept as a version, readable back as the note they came from, in the
    /// note's own format (Markdown here, from the loaded baseline) rather
    /// than DocxXML by default.
    #[test]
    fn discarded_edits_survive_the_note_leaving_the_index() {
        let lib = Lib::new("discarded-kept");
        let mut s = lib.open();
        let d = crate::markdown::parse_file("Base line.\n", "Note", None);
        let id = s.create_markdown(&d, "").unwrap();
        s.load_for_edit(&id, false).unwrap();
        crate::vfs::remove_file(s.path(&id)).unwrap();
        s.list();
        assert!(s.file_path(&id).is_none(), "the listing dropped the id");
        let editor = crate::markdown::parse_file("Typed **before** it vanished.\n", "Note", None);
        s.keep_unsaved(&id, &editor);
        let kept = kept(&s, &id);
        assert!(
            kept.iter()
                .any(|t| t.contains("Typed **before** it vanished.")),
            "kept as Markdown, not DocxXML: {kept:?}"
        );
        let v = &s.versions(&id)[0];
        assert!(v.name.ends_with(".md"), "a Markdown version: {}", v.name);
        assert!(
            s.version_document(&id, &v.name)
                .unwrap()
                .plain_text()
                .contains("Typed before it vanished.")
        );
    }

    /// L2: an export over a library note keeps the replaced text in History
    /// first, and the export itself lands whole (atomic write).
    #[test]
    fn exporting_over_a_note_keeps_what_it_replaces() {
        let lib = Lib::new("export-over-note");
        let mut s = lib.open();
        let d = crate::markdown::parse_file("Original words.\n", "Note", None);
        let id = s.create_markdown(&d, "").unwrap();
        let file = lib.0.join("Note.md");
        assert!(s.snapshot_at(&file));
        assert!(!s.snapshot_at(&lib.0.join("Elsewhere.md")));
        let out = crate::markdown::parse_file("Exported words.\n", "Note", None);
        crate::markdown::export_to(&out, &file, &[], false, &lib.0).unwrap();
        let landed = crate::vfs::read_to_string(&file).unwrap();
        assert!(landed.contains("Exported words."), "{landed}");
        assert!(
            kept(&s, &id).iter().any(|t| t.contains("Original words.")),
            "{:?}",
            kept(&s, &id)
        );
    }

    /// 所有内容 into a folder of its own: whatever picture or file the note shows, wherever the
    /// library keeps it (`.assets/`, or `<note>.assets/` beside the note, at the top or in a
    /// folder), is copied there and the text's addresses reach the copies; names that clash are
    /// numbered; a note with none writes no file.
    #[test]
    fn export_all_content_copies_every_picture_into_the_folder() {
        let lib = Lib::new("export-all-shapes");
        let w = |rel: &str, bytes: &[u8]| {
            let p = lib.0.join(rel);
            crate::vfs::create_dir_all(p.parent().unwrap()).unwrap();
            crate::vfs::write(p, bytes).unwrap();
        };
        w(".assets/1a2b3c4d-pic.png", b"one");
        w(".assets/5e6f7a8b-pic.png", b"two");
        w("Beside.assets/p.png", b"beside");
        w("sub/Deep.assets/q.png", b"deep");
        w(
            "Twice.md",
            b"x\n\n![](.assets/1a2b3c4d-pic.png)\n\n![](.assets/5e6f7a8b-pic.png)\n",
        );
        w("Beside.md", b"![](Beside.assets/p.png)\n");
        w("sub/Deep.md", b"![](Deep.assets/q.png)\n");
        w("Plain.md", b"just words\n");
        let mut s = lib.open();
        s.list();
        let by_rel = |rel: &str, s: &Store| {
            s.index
                .iter()
                .find(|(_, m)| m.rel == rel)
                .map(|(k, _)| k.clone())
                .unwrap()
        };
        let cases: [(&str, &str, &[(&str, &[u8])]); 4] = [
            (
                "two pictures of one name",
                "Twice.md",
                &[("pic.png", b"one"), ("pic-2.png", b"two")],
            ),
            (
                "beside the note, at the top",
                "Beside.md",
                &[("N-1.png", b"beside")],
            ),
            (
                "beside the note, in a folder",
                "sub/Deep.md",
                &[("N-1.png", b"deep")],
            ),
            ("no picture", "Plain.md", &[]),
        ];
        for (what, rel, want) in cases {
            let id = by_rel(rel, &s);
            let disk = s.markdown_text(&id).unwrap();
            // A folder that does not exist yet, outside the library: what a zip is made from.
            let to = crate::test_dir::test_dir("export");
            let out = s
                .export_markdown(
                    &id,
                    &disk,
                    None,
                    Leaves::Beside {
                        dir: &to,
                        stem: "N",
                    },
                )
                .unwrap();
            let got: Vec<(String, Vec<u8>)> = out
                .files
                .iter()
                .map(|(from, rel)| {
                    assert!(rel.starts_with("N.assets/"), "{what}: {rel}");
                    (
                        rel["N.assets/".len()..].to_string(),
                        crate::vfs::read(from).unwrap_or_else(|e| panic!("{what}: {from:?}: {e}")),
                    )
                })
                .collect();
            let want: Vec<(String, Vec<u8>)> = want
                .iter()
                .map(|(n, b)| (n.to_string(), b.to_vec()))
                .collect();
            assert_eq!(got, want, "{what}");
            // Written, every address in the text reaches a file beside it.
            crate::vfs::create_dir_all(&to).unwrap();
            crate::markdown::write_export(&out, &to.join("N.md"), &lib.0).unwrap();
            let mut links = 0;
            for l in out.text.lines().filter_map(|l| l.strip_prefix("![](")) {
                links += 1;
                assert!(to.join(l.trim_end_matches(')')).fs_is_file(), "{what}: {l}");
            }
            assert_eq!(links, want.len(), "{what}");
        }
        // The library's own folder as the target is the one place a picture needs no copy: it is
        // already "beside" the .md there. Never the folder to ask what leaves with a note.
        let id = by_rel("Twice.md", &s);
        let disk = s.markdown_text(&id).unwrap();
        let there = Leaves::Beside {
            dir: &lib.0,
            stem: "N",
        };
        assert!(
            s.export_markdown(&id, &disk, None, there)
                .unwrap()
                .files
                .is_empty()
        );
    }

    /// The shapes a Markdown file has that a re-written export loses.
    const EXPORT_SHAPES: &[(&str, &str)] = &[
        ("single breaks", "one\ntwo\nthree\n\nnext line\nand more\n"),
        ("crlf", "a\r\nb\r\n\r\nc\r\n"),
        ("bom", "\u{feff}hello\nworld\n"),
        (
            "front matter",
            "---\ntags: [a, b]\nauthor: me\n---\nBody\nline\n",
        ),
        ("bullets", "- a\n- b\n* c\n+ d\n"),
        ("numbering", "3. three\n4. four\n\n1) x\n2) y\n"),
        ("loose list", "- a\n\n- b\n\n- c\n"),
        ("tight list", "- a\n- b\n  more of b\n- c\n"),
        (
            "special spaces",
            "one\u{a0}two\u{2003}three\u{3000}four  \nfive\n",
        ),
        ("no final break", "no break at the end"),
        (
            "blocks apart",
            "# Title\n\nFirst paragraph.\n\nSecond one with **bold** and a [link](https://example.com).\n\n- a\n- b\n\n1. x\n2. y\n\n> quote\n\n```\ncode\n```\n",
        ),
        ("empty", ""),
    ];

    /// Markdown pasted into a new note gives the blocks of that Markdown, as opening the same text
    /// as a file does: a blank line only separates blocks, it is no empty paragraph (one is the
    /// `&nbsp;` line). The note saved afterwards says what was pasted, for the shapes a paste can
    /// carry; the others (a line break inside a paragraph, a bullet mark, the numbering style, a
    /// loose list, the line ending, the byte order mark, the front matter) are a paste's lines and
    /// blocks, written as every new block is.
    #[test]
    fn pasted_markdown_is_its_blocks_and_saves_as_the_source() {
        let carried = ["blocks apart", "empty"];
        let lib = Lib::new("paste-shapes");
        let mut s = lib.open();
        for (name, src) in EXPORT_SHAPES {
            let id = s
                .create_markdown(&crate::markdown::parse_file("", name, None), "")
                .unwrap();
            let mut c = crate::editor::core::Core::new(s.load_for_edit(&id, false).unwrap());
            let first = c.doc.blocks[0].id;
            c.sel = crate::editor::core::Selection::caret(crate::editor::core::Pos::new(first, 0));
            c.paste_markdown(src);
            s.save(&id, &c.doc).unwrap();
            let saved = s.markdown_text(&id).unwrap();
            assert!(
                !saved.contains("&nbsp;"),
                "{name}: empty paragraphs came with the paste: {saved:?}"
            );
            if carried.contains(name) {
                assert_eq!(saved, *src, "{name}");
            }
        }
    }

    /// A note that is a Markdown file leaves as its own text, byte for byte: no heading
    /// added, no line break turned into a blank line, nothing re-spelled. The same through
    /// every way out (as written, copied beside a file, as absolute paths).
    #[test]
    fn a_markdown_note_exports_as_its_own_text() {
        let lib = Lib::new("export-exact");
        let mut s = lib.open();
        let dir = lib.0.join("out");
        for (name, src) in EXPORT_SHAPES {
            let doc = crate::markdown::parse_file(src, name, None);
            let id = s.create_markdown(&doc, src).unwrap();
            let disk = s.markdown_text(&id).unwrap();
            assert_eq!(disk, *src, "{name}: the imported file");
            for to in [
                Leaves::Same,
                Leaves::Beside {
                    dir: &dir,
                    stem: name,
                },
            ] {
                let out = s.export_markdown(&id, &disk, None, to).unwrap();
                assert_eq!(out.text, *src, "{name}: {to:?} is not the note's own text");
                assert!(out.files.is_empty(), "{name}");
            }
        }
    }

    /// Only the addresses of pictures change, and only for 所有内容; Delupad's own `delu-id:`
    /// line stays in the library.
    #[test]
    fn export_changes_only_picture_addresses_and_drops_the_id() {
        let lib = Lib::new("export-pictures");
        let mut s = lib.open();
        let assets = Store::assets_in(&lib.0);
        crate::vfs::create_dir_all(&assets).unwrap();
        crate::vfs::write(assets.join("1a2b3c4d-diagram.png"), b"png").unwrap();
        let src = "intro\nline two\n\n![diagram](.assets/1a2b3c4d-diagram.png)\n\n![web](https://example.com/a.png)\n\nafter one\nafter two\n";
        let doc = crate::markdown::parse_file(src, "Pic", None);
        let id = s.create_markdown(&doc, src).unwrap();
        let disk = s.markdown_text(&id).unwrap();
        // Text only: the picture that stays behind leaves its caption; the web one stays.
        let out = s.export_markdown(&id, &disk, None, Leaves::Same).unwrap();
        assert_eq!(
            out.text,
            src.replace("![diagram](.assets/1a2b3c4d-diagram.png)", "diagram")
        );
        assert_eq!(out.pictures, 1);
        // Everything: the picture copied, its address the only change.
        let dir = lib.0.join("out");
        let to = Leaves::Beside {
            dir: &dir,
            stem: "Pic",
        };
        let out = s.export_markdown(&id, &disk, None, to).unwrap();
        assert_eq!(
            out.text,
            src.replace(".assets/1a2b3c4d-diagram.png", "Pic.assets/diagram.png")
        );
        assert_eq!(
            out.files,
            vec![(
                assets.join("1a2b3c4d-diagram.png"),
                "Pic.assets/diagram.png".to_string()
            )]
        );
        // The id Delupad wrote is not the person's text; what they wrote around it stays.
        let with_id = "---\ndelu-id: 5b0c\ntags: [a]\n---\nOne\nTwo\n";
        let out = s.export_markdown(&id, with_id, None, Leaves::Same).unwrap();
        assert_eq!(out.text, "---\ntags: [a]\n---\nOne\nTwo\n");
        let only_id = "---\ndelu-id: 5b0c\n---\nOne\nTwo\n";
        let out = s.export_markdown(&id, only_id, None, Leaves::Same).unwrap();
        assert_eq!(out.text, "One\nTwo\n");
    }

    /// Front matter typed into the page is written above the body, and Undo takes it out again;
    /// another writer's front matter is never replaced.
    #[test]
    fn typed_front_matter_is_kept_over_a_reload() {
        let lib = Lib::new("typed-front");
        let mut s = lib.open();
        let doc = crate::markdown::parse_file("A paragraph.\n", "N", None);
        let id = s.create_markdown(&doc, "A paragraph.\n").unwrap();
        let mut doc = s.load(&id).unwrap();
        let front = "---\ntitle: N\ntags: qa\n---\n";
        doc.front = Some(crate::model::TypedFront {
            was: String::new(),
            now: front.into(),
        });
        s.save(&id, &doc).unwrap();
        let disk = s.markdown_text(&id).unwrap();
        assert!(
            disk.starts_with("---\n") && disk.contains("tags: qa\n"),
            "{disk}"
        );
        assert!(disk.ends_with("A paragraph.\n"), "{disk}");
        // Reloaded: not in the page, still in the file, and a save changes nothing.
        let mut s = lib.open();
        s.list();
        let again = s.load(&id).unwrap();
        assert_eq!(again.blocks.len(), 1);
        s.save(&id, &again).unwrap();
        assert_eq!(s.markdown_text(&id).unwrap(), disk);
        // Undone: the block is the page's again, and out of the file.
        doc.front = Some(crate::model::TypedFront {
            was: front.into(),
            now: String::new(),
        });
        s.save(&id, &doc).unwrap();
        let undone = s.markdown_text(&id).unwrap();
        assert!(!undone.contains("tags"), "{undone}");
        // Another writer's front matter stays.
        let theirs = "---\nauthor: me\n---\nA paragraph.\n";
        crate::vfs::write(s.file_path(&id).unwrap(), theirs).unwrap();
        let mut held = s.load(&id).unwrap();
        held.front = Some(crate::model::TypedFront {
            was: String::new(),
            now: front.into(),
        });
        s.save(&id, &held).unwrap();
        assert_eq!(s.markdown_text(&id).unwrap(), theirs);
    }

    /// Markdown that leaves the library holds no `&nbsp;` and names no file of this library that
    /// does not go with it: a picture leaves its caption, an attached file its name, a web link
    /// stays. Every other byte is the note's.
    #[test]
    fn markdown_that_leaves_holds_no_library_path_and_no_nbsp() {
        let lib = Lib::new("export-leaving");
        let mut s = lib.open();
        let assets = Store::assets_in(&lib.0);
        crate::vfs::create_dir_all(&assets).unwrap();
        crate::vfs::write(assets.join("1a2b3c4d-cat.png"), b"png").unwrap();
        let src = "one\r\n\r\n&nbsp;\r\n\r\ntwo\r\n\r\n![My cat](.assets/1a2b3c4d-cat.png)\r\n\r\n[report.pdf](.assets/report.pdf) and [a note](Other.md)\r\n\r\n![web](https://example.com/a.png)\r\n";
        let doc = crate::markdown::parse_file(src, "Cat", None);
        let id = s.create_markdown(&doc, src).unwrap();
        let disk = s.markdown_text(&id).unwrap();
        let out = s.export_markdown(&id, &disk, None, Leaves::Same).unwrap();
        assert_eq!(
            out.text,
            "one\r\n\r\n\r\n\r\ntwo\r\n\r\nMy cat\r\n\r\nreport.pdf and [a note](Other.md)\r\n\r\n![web](https://example.com/a.png)\r\n"
        );
    }

    /// L6: following a local file's title never replaces a file that took the
    /// new name (another app, a sync service): the rename itself refuses.
    #[test]
    fn following_a_title_never_replaces_a_file_that_appeared() {
        let lib = Lib::new("title-rename-race");
        let mut s = lib.open();
        let old = lib.0.join("Old.md");
        crate::vfs::write(&old, "Old name\n").unwrap();
        let id = s.open_local(&old).unwrap();
        let rival = lib.0.join("Rival.md");
        crate::vfs::write(&rival, "rival\n").unwrap();
        s.follow_title(&id, "Rival", true).unwrap();
        assert_eq!(crate::vfs::read_to_string(&rival).unwrap(), "rival\n");
        assert!(s.file_path(&id).unwrap().ends_with("Old.md"));
        assert!(old.fs_exists());
        // A free name still takes the rename.
        s.follow_title(&id, "Renamed", true).unwrap();
        assert!(lib.0.join("Renamed.md").fs_exists());
        assert!(!old.fs_exists());
    }

    /// C04-06: a save replaces the note's file but keeps the mode the user gave it.
    #[cfg(unix)]
    #[test]
    fn a_save_keeps_the_file_mode() {
        use std::os::unix::fs::PermissionsExt as _;
        let lib = Lib::new("keep-mode");
        let mut s = lib.open();
        let d = crate::markdown::parse_file("Body.\n", "Note", None);
        let id = s.create_markdown(&d, "").unwrap();
        let file = lib.0.join("Note.md");
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        let before = crate::vfs::read_to_string(&file).unwrap();
        s.replace_text(&id, "Changed.\n", &before).unwrap();
        assert_eq!(crate::vfs::read_to_string(&file).unwrap(), "Changed.\n");
        let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    /// C04-02: the note's file is written but the index write after it fails; the next save of the
    /// page is not refused as "changed by another instance".
    #[cfg(unix)]
    #[test]
    fn a_failed_index_write_does_not_block_the_next_save() {
        let lib = Lib::new("index-write-fails");
        let mut s = lib.open();
        let id = s.create_from(&doc("Page")).unwrap();
        let mut d = s.load(&id).unwrap();
        let shards = lib
            .dev_file(&device().id, &id)
            .parent()
            .unwrap()
            .to_path_buf();
        // A save in the same second as the create changes nothing in the index: one second later it does.
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let mut guard = PermGuard::new();
        guard.freeze(&shards, 0o555);
        d.blocks.push(crate::model::Block::text("first edit"));
        let first = s.save(&id, &d);
        guard.thaw();
        assert!(first.is_err(), "the index write fails: {first:?}");
        d.blocks.push(crate::model::Block::text("second edit"));
        s.save(&id, &d).expect("the next save goes through");
        assert!(s.load(&id).unwrap().blocks.len() >= 2);
    }

    #[test]
    fn restore_writes_the_snapshot_bytes() {
        let lib = Lib::new("restore-exact");
        let mut s = lib.open();
        let d = crate::markdown::parse_file("First.\n", "Note", None);
        let id = s.create_markdown(&d, "").unwrap();
        let file = lib.0.join("Note.md");
        let first = crate::vfs::read_to_string(&file).unwrap();
        let kept = "\u{feff}First kept   \r\n\r\nSecond para.\r\n";
        s.replace_text(&id, kept, &first).unwrap();
        assert!(s.save_version_now(&id).unwrap());
        let name = s.versions(&id)[0].name.clone();
        s.replace_text(&id, "Later text.\n", kept).unwrap();
        // The app's restore flow: restore, then save the returned document.
        let doc = s.restore_version(&id, &name).unwrap();
        s.save(&id, &doc).unwrap();
        assert_eq!(
            crate::vfs::read_to_string(&file).unwrap(),
            kept,
            "restored file equals the snapshot byte for byte"
        );
        let versions = s.versions(&id);
        assert_eq!(
            s.version_text(&id, &versions[0].name).unwrap(),
            "Later text.\n"
        );
    }

    /// Every snapshot, and its label and pin, `secs` older: a pause, without a clock.
    fn pause(lib: &Lib, id: &str, secs: u64) {
        let dir = lib.0.join(".delu/library/history").join(id);
        for e in crate::vfs::read_dir(&dir).unwrap().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some((ms, rest)) = name.split_once('-') else {
                continue;
            };
            let ms: u64 = ms.parse().unwrap();
            let older = format!("{:013}-{rest}", ms - secs * 1000);
            crate::vfs::rename(e.path(), dir.join(older)).unwrap();
        }
    }

    /// Notes must be recoverable: the first change after a pause keeps the text
    /// from before it, whatever was kept earlier. The text now in the note is
    /// not a version, so one edit after the first text makes one entry.
    #[test]
    fn an_edit_after_a_pause_keeps_the_text_from_before_it() {
        let lib = Lib::new("edit-after-pause");
        let mut s = lib.open();
        let parse = |body: &str| crate::markdown::parse_file(body, "Note", None);
        let id = s.create_markdown(&parse(""), "").unwrap();
        let file = lib.0.join("Note.md");
        let read = || crate::vfs::read_to_string(&file).unwrap();
        let kept = |s: &Store| -> Vec<String> {
            s.versions(&id)
                .iter()
                .map(|v| s.version_text(&id, &v.name).unwrap())
                .collect()
        };
        s.load_for_edit(&id, false).unwrap();
        // The first text, a pause, more: one version, the first text.
        s.save_editor(&id, &parse("First.\n")).unwrap();
        let first = read();
        s.save_editor(&id, &parse("First. Second.\n")).unwrap();
        assert_eq!(kept(&s), std::slice::from_ref(&first));
        // Typing on within five minutes of that version adds none.
        s.save_editor(&id, &parse("First. Second. Third.\n"))
            .unwrap();
        assert_eq!(kept(&s), std::slice::from_ref(&first));
        // A pause longer than five minutes: the text from before the next change.
        pause(&lib, &id, crate::versions::MIN_INTERVAL + 1);
        let before_pause = read();
        s.save_editor(&id, &parse("First. Second. Third. Fourth.\n"))
            .unwrap();
        assert_eq!(kept(&s), [before_pause, first]);
    }

    /// Restore this version, then Undo and Redo: the file is byte for byte the
    /// note from before, and then the version again, properties and all.
    #[test]
    fn a_restore_is_undone_properties_and_all() {
        for (was, now) in [
            (
                "---\nstatus: draft\n---\n\n",
                "---\nstatus: sent\ntags: [a]\n---\n\n",
            ),
            ("", "---\nstatus: sent\n---\n\n"),
            ("---\nstatus: draft\n---\n\n", ""),
            ("", ""),
        ] {
            let lib = Lib::new("restore-undo");
            let mut s = lib.open();
            let d = crate::markdown::parse_file("Old words.\n", "Note", None);
            let id = s.create_markdown(&d, was).unwrap();
            let file = lib.0.join("Note.md");
            let read = || crate::vfs::read_to_string(&file).unwrap();
            let old = read();
            assert!(s.save_version_now(&id).unwrap());
            let name = s.versions(&id)[0].name.clone();
            let new = format!("{now}New words.\n");
            s.replace_text(&id, &new, &old).unwrap();

            let mut core = crate::editor::core::Core::new(s.load_for_edit(&id, false).unwrap());
            let before = own_front(&s.front_matter_of(&id));
            let restored = s.restore_version(&id, &name).unwrap();
            s.save(&id, &restored).unwrap();
            core.restore_document(restored, before, own_front(&s.front_matter_of(&id)));
            assert_eq!(read(), old, "{was:?} {now:?}");

            assert!(core.undo());
            s.save_editor(&id, &core.doc).unwrap();
            assert_eq!(read(), new, "undone: {was:?} {now:?}");

            assert!(core.redo());
            s.save_editor(&id, &core.doc).unwrap();
            assert_eq!(read(), old, "redone: {was:?} {now:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn replace_text_failed_write_leaves_the_old_file() {
        let lib = Lib::new("replace-text-failed-write");
        let mut s = lib.open();
        let d = crate::markdown::parse_file("Body.\n", "Note", None);
        let id = s.create_markdown(&d, "").unwrap();
        let file = lib.0.join("Note.md");
        let before = crate::vfs::read_to_string(&file).unwrap();
        // The note's folder stops accepting the temporary file the atomic
        // write renames over it.
        let mut guard = PermGuard::new();
        guard.freeze(&lib.0, 0o555);
        let written = s.replace_text(&id, "Picked.\n", &before);
        guard.thaw();
        assert!(written.is_err(), "the write itself fails: {written:?}");
        assert_eq!(crate::vfs::read_to_string(&file).unwrap(), before);
    }

    /// #237: the older layout (everything at the root) is read the same way,
    /// and taking a file away leaves it in the library rather than destroying it.
    #[test]
    fn unused_assets_sweep_reads_the_old_layout() {
        let d = crate::test_dir::test_dir("fdl-test-unused");
        std::fs::create_dir_all(d.join("docs")).unwrap();
        std::fs::create_dir_all(d.join("trash")).unwrap();
        std::fs::create_dir_all(d.join("assets")).unwrap();
        std::fs::write(d.join("format.json"), "{}").unwrap();
        std::fs::write(
            d.join("docs/a.xml"),
            "<title>A</title><img src=\"assets/used.png\"/>",
        )
        .unwrap();
        std::fs::write(
            d.join("docs/a.xml.bak"),
            "<title>A</title><img src=\"assets/bak-only.png\"/>",
        )
        .unwrap();
        std::fs::write(d.join("trash/b.xml"), "trash-only.png").unwrap();
        std::fs::write(d.join("assets/used.png"), b"12345").unwrap();
        std::fs::write(d.join("assets/bak-only.png"), b"12").unwrap();
        std::fs::write(d.join("assets/trash-only.png"), b"123").unwrap();
        std::fs::write(d.join("assets/lonely.png"), b"1234567").unwrap();
        std::fs::write(d.join("assets/.hidden.png"), b"1").unwrap();
        let unused = Store::unused_assets_at(d.clone(), vec![], vec![], vec![]).unwrap();
        assert_eq!(unused, vec![("lonely.png".to_string(), 7)]);
        assert_eq!(
            Store::remove_unused_assets(
                &d,
                &unused.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>()
            ),
            1
        );
        assert!(!d.join("assets/lonely.png").exists());
        assert!(
            removed(&d.join("removed-assets"))
                .join("lonely.png")
                .exists()
        );
        assert!(
            d.join("assets/used.png").exists()
                && d.join("assets/trash-only.png").exists()
                && d.join("assets/bak-only.png").exists()
        );
        // Path tricks and vanished files are skipped, not taken.
        assert_eq!(
            Store::remove_unused_assets(
                &d,
                &[
                    "../escape.png".into(),
                    "no-such.png".into(),
                    ".hidden.png".into()
                ]
            ),
            0
        );
    }

    #[test]
    fn file_history_ignores_external_creations() {
        let lib = Lib::new("file-journal");
        let mut local = lib.open();
        let mut other = lib.open();
        let journal = local.track_file_changes();
        let external = other.create_from(&doc("external")).unwrap();
        let own = local.create_folder("own", None).unwrap();
        local.list();
        let changes = journal.take();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].id, own);
        local.apply_file_history(&changes, false).unwrap();
        assert!(local.list().iter().any(|e| e.id == external));
        assert_eq!(local.load(&external).unwrap().title.text, "external");
        local.apply_file_history(&changes, true).unwrap();
        assert!(local.list().iter().any(|e| e.id == own));
    }

    #[test]
    fn tree_history_uses_fresh_disk_positions() {
        let lib = Lib::new("tree-journal");
        let mut local = lib.open();
        let a = local.create_folder("a", None).unwrap();
        let b = local.create_folder("b", None).unwrap();
        let page = local.create_from(&doc("page")).unwrap();
        let mut other = lib.open();
        other.set_parent(&page, Some(&a)).unwrap();
        let journal = local.track_file_changes();
        local.set_parent(&page, Some(&b)).unwrap();
        let changes = journal.take();
        local.apply_file_history(&changes, false).unwrap();
        assert_eq!(local.index[&page].parent.as_ref(), Some(&a));
    }

    #[test]
    fn index_keeps_entries_of_unknown_kinds() {
        // A newer build's file kind: this build neither lists it nor drops its entry.
        let lib = Lib::new("foreign");
        let mut s = lib.open();
        let (id, doc) = s.create().unwrap();
        let folder = s.create_folder("草图", None).unwrap();
        crate::vfs::write(lib.0.join("草图/新东西.future"), "{}").unwrap();
        // Written by another device running the newer build.
        let newer = Device {
            id: "newer".into(),
            ..Default::default()
        };
        meta::commit(
            &lib.0,
            &newer,
            &Default::default(),
            vec![
                ("keep-me".into(), "path".into(), "草图/新东西.future".into()),
                ("keep-me".into(), "pinned".into(), true.into()),
            ],
            &mut vec![],
        )
        .unwrap();
        let entry = |key: &str| lib.index().get(key).map(|a| (a.id.clone(), a.pinned));
        assert!(s.list().iter().all(|e| e.id != "keep-me"));
        s.save(&id, &doc).unwrap();
        assert_eq!(entry("草图/新东西.future"), Some(("keep-me".into(), true)));
        // Renaming its folder takes the entry along.
        s.rename(&folder, "图").unwrap();
        assert_eq!(
            (entry("草图/新东西.future"), entry("图/新东西.future")),
            (None, Some(("keep-me".into(), true)))
        );
    }

    /// A column resized in a library Markdown file is there after reopening (the store
    /// opened again, as on the next launch), while the file keeps its bytes; a table whose
    /// columns changed in another editor starts from its text again.
    #[test]
    fn markdown_table_widths_survive_reopening() {
        let lib = Lib::new("md-widths");
        let text = "# 表\n\n| a | b |\n| --- | --- |\n| 1 | 2 |\n\n> | x | y | z |\n> | - | - | - |\n> | 1 | 2 | 3 |\n";
        let s = lib.open();
        crate::vfs::write(lib.0.join("Tables.md"), text).unwrap();
        drop(s);
        let mut s = lib.open();
        let id = s
            .list()
            .into_iter()
            .find(|e| e.title == "Tables")
            .unwrap()
            .id;
        let widths = |d: &Document| {
            let mut out = vec![];
            fn walk(b: &[crate::model::Block], out: &mut Vec<Vec<f32>>) {
                for b in b {
                    if let crate::model::BlockKind::Table(t) = &b.kind {
                        out.push(t.col_widths.clone());
                    }
                    walk(&b.children, out);
                }
            }
            walk(&d.blocks, &mut out);
            out
        };
        let mut d = s.load_for_edit(&id, false).unwrap();
        let own = widths(&d);
        // Untouched: nothing kept.
        s.save(&id, &d).unwrap();
        assert!(
            s.list()
                .into_iter()
                .find(|e| e.id == id)
                .unwrap()
                .meta
                .table_widths
                .is_empty()
        );
        let crate::model::BlockKind::Table(t) = &mut d
            .blocks
            .iter_mut()
            .find(|b| matches!(b.kind, crate::model::BlockKind::Quote))
            .unwrap()
            .children[0]
            .kind
        else {
            panic!()
        };
        t.col_widths = vec![300., 90., 140.];
        s.save(&id, &d).unwrap();
        assert_eq!(
            crate::vfs::read_to_string(lib.0.join("Tables.md")).unwrap(),
            text,
            "the file is as it was"
        );
        drop(s);
        let s = lib.open();
        let d = s.load_for_edit(&id, false).unwrap();
        assert_eq!(widths(&d), vec![own[0].clone(), vec![300., 90., 140.]]);
        // Another editor adds a column: that table's widths are its text's again.
        drop(s);
        crate::vfs::write(
            lib.0.join("Tables.md"),
            text.replace(
                "| x | y | z |\n> | - | - | - |\n> | 1 | 2 | 3 |",
                "| x | y | z | w |\n> | - | - | - | - |\n> | 1 | 2 | 3 | 4 |",
            ),
        )
        .unwrap();
        let s = lib.open();
        let d = s.load_for_edit(&id, false).unwrap();
        assert_eq!(widths(&d)[1].len(), 4);
        assert_ne!(widths(&d)[1][0], 300.);
    }

    /// The same in a DocxXML page (job md-compat 4: not a second bug): its `<colgroup>` holds them.
    #[test]
    fn docxml_table_widths_survive_reopening() {
        let lib = Lib::new("xml-widths");
        let mut s = lib.open();
        let mut d = docxml::parse("<title>T</title>\n<table><colgroup><col width=\"100\"/><col width=\"100\"/></colgroup><tbody><tr><td><p>a</p></td><td><p>b</p></td></tr></tbody></table>\n").unwrap();
        let id = s.create_from(&d).unwrap();
        let crate::model::BlockKind::Table(t) = &mut d.blocks[0].kind else {
            panic!()
        };
        t.col_widths = vec![260., 80.];
        s.save(&id, &d).unwrap();
        drop(s);
        let s = lib.open();
        let crate::model::BlockKind::Table(t) =
            &s.load_for_edit(&id, false).unwrap().blocks[0].kind
        else {
            panic!()
        };
        assert_eq!(t.col_widths, vec![260., 80.]);
    }

    /// A picture an Obsidian note links as `file://…?lastModify=…` is drawn from (and exported
    /// from) the file itself: decoded, the query off.
    #[test]
    fn file_urls_with_a_query_reach_the_picture() {
        let lib = Lib::new("file-query");
        let s = lib.open();
        let pic = lib.0.join("讲 义/fig.png");
        crate::vfs::create_dir_all(pic.parent().unwrap()).unwrap();
        crate::vfs::write(&pic, b"png").unwrap();
        let url = format!(
            "file://{}{}?lastModify=1795682442",
            if cfg!(windows) { "/" } else { "" },
            pic.to_string_lossy()
                .replace('\\', "/")
                .replace("讲 义", "%E8%AE%B2%20%E4%B9%89")
        );
        assert_eq!(image_path_in(&lib.0, &url), Some(pic.clone()));
        assert_eq!(export_path_in(&lib.0, &url), pic.fs_canonicalize().ok());
        drop(s);
    }

    const NAME_BYTES_FOR_TEST: usize = 120;

    /// A title's text, `n` characters of every script a title can hold: Latin, CJK, emoji (also
    /// joined ones), combining marks, the characters no file name may have, dots and spaces.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "an index into a short list"
    )]
    fn wild_title(seed: &mut u64, n: usize) -> String {
        const PARTS: [&str; 30] = [
            "a",
            "Parking",
            " ",
            "  ",
            ".",
            "/",
            "\\",
            ":",
            "*",
            "?",
            "\"",
            "<",
            ">",
            "|",
            "你",
            "好",
            "世界",
            "日本語",
            "한국어",
            "🙂",
            "👩\u{200d}👩\u{200d}👧",
            "🇨🇳",
            "e\u{301}",
            "\u{1f3fd}",
            "ä",
            "\t",
            "\n",
            "CON",
            "#",
            "- ",
        ];
        let mut out = String::new();
        while out.chars().count() < n {
            *seed ^= *seed << 13;
            *seed ^= *seed >> 7;
            *seed ^= *seed << 17;
            out.push_str(PARTS[(*seed % PARTS.len() as u64) as usize]);
        }
        out
    }

    /// The file name is shortened, the title is not: a title of any length, in any script,
    /// comes back from the disk whole after a save, however the note got its title (a title
    /// edit, an import, a new note), and the body is untouched. A loss here is the P0 of the web
    /// QA log (entry 21): a paragraph joined into the title, cut to the file name on a reload.
    #[test]
    fn a_title_of_any_text_survives_a_save_and_a_reload() {
        // One library holds every round (16 notes), as one library holds every case of the
        // preserve matrix; each step that is "after a reload" opens it afresh, once for all
        // the rounds. The import path has a library of its own: a note made with a title and
        // the note whose title was edited into it would otherwise share a name.
        let mut seed = 0x2545_F491_4F6C_DD1D_u64;
        let mut rounds: Vec<(usize, String, &str)> = vec![];
        for round in 0..16usize {
            let want = {
                let n = [3, 40, 119, 120, 121, 200, 380, 700][round % 8];
                let t = wild_title(&mut seed, n);
                t.trim().to_string()
            };
            if want.is_empty() {
                continue;
            }
            // 8 lengths x 2 front matters: each pair once in 16 rounds (48 rounds hit the same
            // eight pairs six times each).
            let front = ["", "---\nid: 01JET5W3CQ8M2K4N6P7R9S0TVX\ntags: [a]\n---\n"][round / 8];
            rounds.push((round, want, front));
        }
        let lib = Lib::new("wild-title");
        let mut s = lib.open();
        let mut ids = vec![];
        for (_, want, front) in &rounds {
            let id = s
                .create_markdown(
                    &crate::markdown::parse_file("The body.\n\nSecond.\n", "Note", None),
                    front,
                )
                .unwrap();
            // a title edit: Backspace at the start of the first paragraph does this
            let mut d = s.load_for_edit(&id, false).unwrap();
            d.title = crate::model::RichText::plain(want);
            s.save_editor_naming_later(&id, &d).unwrap();
            s.follow_name(&id, want).unwrap();
            ids.push(id);
        }
        drop(s);
        let s = lib.open();
        for ((round, want, front), id) in rounds.iter().zip(&ids) {
            let d = s.load(id).unwrap();
            assert_eq!(
                d.title.text, *want,
                "round {round}: the title after a reload"
            );
            assert_eq!(
                d.plain_text(),
                "The body.\nSecond.",
                "round {round}: the body"
            );
            let path = s.file_path(id).expect("the note's file");
            assert!(path.is_file(), "round {round}: {path:?} is on the disk");
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            assert!(
                name.len() <= NAME_BYTES_FOR_TEST + 3,
                "round {round}: {name:?}"
            );
            if front.starts_with("---") {
                let text = crate::vfs::read_to_string(&path).unwrap();
                assert!(
                    text.contains("tags: [a]"),
                    "the other properties stay: {text}"
                );
            }
        }
        drop(s);
        // saved again unchanged: still whole, and the file is not rewritten
        let mut s = lib.open();
        for ((round, _, _), id) in rounds.iter().zip(&ids) {
            let before = crate::vfs::read_to_string(s.file_path(id).unwrap()).unwrap();
            let d = s.load_for_edit(id, false).unwrap();
            s.save_editor_naming_later(id, &d).unwrap();
            assert_eq!(
                crate::vfs::read_to_string(s.file_path(id).unwrap()).unwrap(),
                before,
                "round {round}: a save of the same page changes nothing"
            );
        }
        drop(s);
        // an import or a new note with that title: named at once
        let lib = Lib::new("wild-title-import");
        let mut s = lib.open();
        let mut made = vec![];
        for (_, want, _) in &rounds {
            made.push(
                s.create_markdown(&crate::markdown::parse_file("Imported.\n", want, None), "")
                    .unwrap(),
            );
        }
        drop(s);
        let s = lib.open();
        for ((round, want, _), b) in rounds.iter().zip(&made) {
            assert_eq!(
                s.load(b).unwrap().title.text,
                *want,
                "round {round}: a note made with that title"
            );
        }
    }

    /// The same for a file opened where it is (本机文件): its name is cut and cleaned, its title is not.
    #[test]
    fn a_local_files_long_title_survives_its_rename() {
        let lib = Lib::new("local-title");
        let mut s = lib.open();
        let dir = crate::test_dir::test_dir("fdl-local");
        let file = dir.join("Draft.md");
        std::fs::write(&file, "---\nauthor: me\n---\nBody.\n").unwrap();
        let id = s.open_local(&file).unwrap();
        let want = format!("Why: a/b {} — 你好 🙂", "long ".repeat(60));
        let want = want.trim().to_string();
        let mut d = s.load_for_edit(&id, false).unwrap();
        d.title = crate::model::RichText::plain(&want);
        s.save(&id, &d).unwrap();
        let path = s.file_path(&id).unwrap();
        let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
        assert!(stem.len() <= 120 && stem != "Draft", "{stem}");
        let text = crate::vfs::read_to_string(&path).unwrap();
        assert!(
            text.contains("author: me") && text.contains("Body."),
            "{text}"
        );
        assert_eq!(
            crate::markdown::parse_file(&text, &stem, None).title.text,
            want
        );
    }

    /// A rename from the sidebar (the page is not open) keeps a long or colon-ed name whole too.
    #[test]
    fn renaming_a_markdown_page_to_a_long_name_keeps_the_whole_name() {
        let lib = Lib::new("rename-long");
        let mut s = lib.open();
        let id = s
            .create_markdown(&crate::markdown::parse_file("Body.\n", "Note", None), "")
            .unwrap();
        let want = format!("Why: {}", "long and winding ".repeat(20));
        let want = want.trim();
        s.rename(&id, want).unwrap();
        drop(s);
        let s = lib.open();
        assert_eq!(s.load(&id).unwrap().title.text, want);
        assert_eq!(s.load(&id).unwrap().plain_text(), "Body.");
    }

    /// A long title that goes back to a short one leaves the file as it was: the key goes too.
    #[test]
    fn a_title_key_goes_when_the_title_fits_its_name_again() {
        for front in ["", "---\nstatus: draft\n---\n\n"] {
            let lib = Lib::new("key-goes");
            let mut s = lib.open();
            let id = s
                .create_markdown(&crate::markdown::parse_file("Body.\n", "Note", None), front)
                .unwrap();
            let file = s.file_path(&id).unwrap();
            let before = crate::vfs::read_to_string(&file).unwrap();
            let mut d = s.load_for_edit(&id, false).unwrap();
            d.title = crate::model::RichText::plain("Note".repeat(60));
            s.save(&id, &d).unwrap();
            let file = s.file_path(&id).unwrap();
            assert!(
                crate::vfs::read_to_string(&file)
                    .unwrap()
                    .contains("title: ")
            );
            let mut d = s.load_for_edit(&id, false).unwrap();
            assert_eq!(d.title.text, "Note".repeat(60));
            d.title = crate::model::RichText::plain("Note");
            s.save(&id, &d).unwrap();
            let file = s.file_path(&id).unwrap();
            assert_eq!(
                crate::vfs::read_to_string(&file).unwrap(),
                before,
                "front {front:?}"
            );
        }
    }

    /// A library with these files (relative path, text) written before the store opens it.
    fn lib_with(name: &str, files: &[(&str, &str)]) -> (Lib, Store) {
        let lib = Lib::new(name);
        std::fs::create_dir_all(&lib.0).unwrap();
        for (n, t) in files {
            std::fs::write(lib.0.join(n), t).unwrap();
        }
        let s = lib.open();
        (lib, s)
    }

    fn id_of(s: &mut Store, rel: &str) -> String {
        s.list().into_iter().find(|e| e.meta.rel == rel).unwrap().id
    }

    fn only_md(lib: &Lib) -> (String, String) {
        let f = std::fs::read_dir(&lib.0)
            .unwrap()
            .filter_map(|e| e.ok())
            .find(|e| e.path().extension().is_some_and(|x| x == "md"))
            .unwrap();
        (
            f.file_name().to_string_lossy().into_owned(),
            std::fs::read_to_string(f.path()).unwrap(),
        )
    }

    /// Delu never edits or removes front matter it did not write: a `title:` of the author's
    /// stays as it is through a sidebar rename and an editor title edit; the title typed, which
    /// the file name cannot say whole, goes in Delu's own `delu-title:`.
    #[test]
    fn an_authors_title_key_is_never_rewritten_by_a_rename_or_a_title_edit() {
        let text = "---\ntitle: My Post\ndate: 2024-01-01\n---\n\nBody.\n";
        let (lib, mut s) = lib_with("author-key", &[("draft-3.md", text)]);
        let id = id_of(&mut s, "draft-3.md");
        s.rename(&id, "Why? cars").unwrap();
        let (name, now) = only_md(&lib);
        assert_ne!(name, "draft-3.md", "the file is renamed");
        let with =
            |t: &str| text.replace("\n---\n\nBody", &format!("\ndelu-title: {t}\n---\n\nBody"));
        assert_eq!(
            now,
            with("Why? cars"),
            "the author's lines as they were, and Delu's"
        );
        // the same through the editor
        let mut d = s.load_for_edit(&id, false).unwrap();
        assert_eq!(d.title.text, "Why? cars", "the page shows the title typed");
        d.title = crate::model::RichText::plain("Other: way");
        s.save(&id, &d).unwrap();
        assert_eq!(only_md(&lib).1, with("\"Other: way\""));
        // a title the new name says whole: Delu's key goes, the file is as the author had it
        let mut d = s.load_for_edit(&id, false).unwrap();
        d.title = crate::model::RichText::plain("Plain");
        s.save(&id, &d).unwrap();
        assert_eq!(only_md(&lib), ("Plain.md".to_string(), text.to_string()));
        // a block-style key too
        let block = "---\ntitle: >\n  A folded\n  title\nid: 1\n---\n\nBody.\n";
        let (lib, mut s) = lib_with("author-block", &[("Post.md", block)]);
        let id = id_of(&mut s, "Post.md");
        let mut d = s.load_for_edit(&id, false).unwrap();
        d.title = crate::model::RichText::plain("Why? not");
        s.save(&id, &d).unwrap();
        assert_eq!(
            only_md(&lib).1,
            block.replace("\n---\n\nBody", "\ndelu-title: Why? not\n---\n\nBody")
        );
    }

    /// A long title beside the author's `title:`: whole after a reload (in `delu-title:`), the
    /// graph's title is still the author's, undone it leaves the bytes (CRLF, blank lines) as they
    /// were, and it goes with the author's key.
    #[test]
    fn a_long_title_beside_an_authors_key_is_whole_after_a_reload() {
        let long = "word ".repeat(70).trim().to_string();
        for text in [
            "---\ntitle: My Post\ndate: 2024-01-01\n---\n\nBody.\n".to_string(),
            "---\r\ntitle: My Post\r\ndate: 2024-01-01\r\n---\r\n\r\n\r\nBody.\r\n".to_string(),
        ] {
            let (lib, mut s) = lib_with("long-beside", &[("Note.md", &text)]);
            let id = id_of(&mut s, "Note.md");
            let mut d = s.load_for_edit(&id, false).unwrap();
            d.title = crate::model::RichText::plain(&long);
            s.save(&id, &d).unwrap();
            let (name, now) = only_md(&lib);
            assert!(name.len() <= 123, "{name}");
            assert!(
                now.contains("title: My Post") && now.contains("delu-title: "),
                "{now:?}"
            );
            assert_eq!(
                delu_md::title(&now, "x"),
                "My Post",
                "the graph reads the author's"
            );
            drop(s);
            let mut s = lib.open();
            let id = id_of(&mut s, &name);
            let mut d = s.load_for_edit(&id, false).unwrap();
            assert_eq!(d.title.text, long, "every character, after a reload");
            // taken back: the file is as it was
            d.title = crate::model::RichText::plain("Note");
            s.save(&id, &d).unwrap();
            assert_eq!(only_md(&lib), ("Note.md".to_string(), text.clone()));
        }
        // the author's key is gone (edited out of the file): Delu's own `title:` takes over
        let text = "---\ntitle: My Post\n---\n\nBody.\n";
        let (lib, mut s) = lib_with("long-gone", &[("Note.md", text)]);
        let id = id_of(&mut s, "Note.md");
        let mut d = s.load_for_edit(&id, false).unwrap();
        d.title = crate::model::RichText::plain(&long);
        s.save(&id, &d).unwrap();
        let (name, now) = only_md(&lib);
        std::fs::write(lib.0.join(&name), now.replace("title: My Post\n", "")).unwrap();
        let mut d = s.load_for_edit(&id, false).unwrap();
        assert_eq!(d.title.text, long);
        d.title = crate::model::RichText::plain(format!("{long} more"));
        s.save(&id, &d).unwrap();
        let (_, now) = only_md(&lib);
        assert!(
            now.contains("\ntitle: ") && !now.contains("delu-title"),
            "{now:?}"
        );
        // a delu-title that is not this file's name's slug is not read
        let stale = "---\ntitle: My Post\ndelu-title: Something else?\n---\n\nBody.\n";
        assert_eq!(
            crate::markdown::parse_file(stale, "Note", None).title.text,
            "Note"
        );
        let held = "---\ntitle: My Post\ndelu-title: Note?\n---\n\nBody.\n";
        assert_eq!(
            crate::markdown::parse_file(held, "Note？", None).title.text,
            "Note?"
        );
    }

    /// A share link stops when its note is in the Trash and not otherwise, so the two must be
    /// told apart by the note id.
    #[test]
    fn a_trashed_note_is_found_by_its_note_id() {
        let note = "01ARZ3NDEKTSV4RRFFQ69G5FAV";
        let text = format!("---\ndelu-id: {note}\n---\n\nBody words.\n");
        let (_lib, mut s) = lib_with("trash-note-id", &[("Note.md", text.as_str())]);
        let id = id_of(&mut s, "Note.md");
        let (read, doc) = s.load_with_text(&id).unwrap();
        assert_eq!(read, text);
        assert!(!doc.blocks.is_empty());
        let listed: Vec<_> = s.listed_note_ids().collect();
        assert_eq!(listed, [(id.as_str(), Some(note))]);
        assert!(!s.note_in_trash(note), "still in the library");
        s.delete(&id, None).unwrap();
        assert!(s.note_in_trash(note));
        assert!(!s.note_in_trash("01BX6F3KP00000000000000000"));
        s.restore(&id).unwrap();
        let id = id_of(&mut s, "Note.md");
        assert!(s.may_carry_note_id(&id, note));
        assert!(!s.may_carry_note_id(&id, "01BX6F3KP00000000000000000"));
        assert!(
            s.may_carry_note_id("never-listed", note),
            "unknown is looked at"
        );
        assert!(!s.note_in_trash(note));
    }

    /// A duplicate is a note of its own. With the original's `delu-id:` the two would be one note
    /// to its comments and to a share link.
    #[test]
    fn a_duplicate_does_not_carry_the_note_id() {
        let note = "01ARZ3NDEKTSV4RRFFQ69G5FAV";
        for (name, front, kept) in [
            (
                "dup-own-id",
                format!("tags: [x]\ndelu-id: {note}\n"),
                "tags: [x]",
            ),
            (
                "dup-legacy-id",
                format!("tags: [y]\nid: {note}\n"),
                "tags: [y]",
            ),
            ("dup-their-id", "id: mine-7\n".to_owned(), "id: mine-7"),
        ] {
            let text = format!("---\n{front}---\n\nBody words.\n");
            let (_lib, mut s) = lib_with(name, &[("Note.md", text.as_str())]);
            let id = id_of(&mut s, "Note.md");
            let copy = s.duplicate(&id, "Copy").unwrap();
            let copied = std::fs::read_to_string(s.file_path(&copy).unwrap()).unwrap();
            assert!(!copied.contains(note), "{copied}");
            assert!(
                copied.contains(kept) && copied.contains("Body words."),
                "{copied}"
            );
            let original = std::fs::read_to_string(s.file_path(&id).unwrap()).unwrap();
            assert_eq!(original, text);
        }
    }

    /// The reader's `id:` splice: only that line changes, the editor's next
    /// save keeps it (and does not refuse over the baseline moving), and
    /// removing it restores the author's bytes.
    #[test]
    fn set_note_id_splices_only_the_id_line_and_survives_a_save() {
        let text = "---\ntags: [x]\n---\n\nBody words.\n";
        let (lib, mut s) = lib_with("note-id", &[("Note.md", text)]);
        let id = id_of(&mut s, "Note.md");
        let mut d = s.load_for_edit(&id, false).unwrap();
        assert!(
            s.set_note_id(&id, Some("01ARZ3NDEKTSV4RRFFQ69G5FAV"))
                .unwrap()
        );
        let (_, now) = only_md(&lib);
        assert_eq!(
            now,
            "---\ntags: [x]\ndelu-id: 01ARZ3NDEKTSV4RRFFQ69G5FAV\n---\n\nBody words.\n"
        );
        assert!(
            !s.set_note_id(&id, Some("01ARZ3NDEKTSV4RRFFQ69G5FAV"))
                .unwrap(),
            "idempotent"
        );
        // The editor's own save after the splice: baseline followed, line kept.
        d.title = crate::model::RichText::plain("Note");
        s.save_editor(&id, &d).unwrap();
        let (_, now) = only_md(&lib);
        assert!(
            now.contains("\ndelu-id: 01ARZ3NDEKTSV4RRFFQ69G5FAV\n"),
            "{now:?}"
        );
        assert!(s.set_note_id(&id, None).unwrap());
        let (_, now) = only_md(&lib);
        assert!(!now.contains("01ARZ3NDEKTSV4RRFFQ69G5FAV"), "{now:?}");
        assert!(now.contains("Body words."), "{now:?}");
    }

    /// The splice preserves bytes: CRLF, BOM, no final newline, comments
    /// and key order survive; a foreign `id:` is never touched (ours goes
    /// beside it as `delu-id:` and removal takes only ours); frontmatter
    /// that does not parse is left alone; the listing's Edited does not
    /// move.
    #[test]
    fn set_note_id_preserves_bytes_and_never_touches_a_foreign_id() {
        let (lib, mut s) = lib_with(
            "note-id-bytes",
            &[(
                "Note.md",
                "---\r\n# keep me\r\ntags: [x]\r\n---\r\n\r\nBody.\r\n",
            )],
        );
        let id = id_of(&mut s, "Note.md");
        let listed_before = s
            .list()
            .into_iter()
            .find(|e| e.id == id)
            .unwrap()
            .meta
            .modified;
        assert!(
            s.set_note_id(&id, Some("01ARZ3NDEKTSV4RRFFQ69G5FAV"))
                .unwrap()
        );
        let (_, now) = only_md(&lib);
        assert_eq!(
            now,
            "---\r\n# keep me\r\ntags: [x]\r\ndelu-id: 01ARZ3NDEKTSV4RRFFQ69G5FAV\r\n---\r\n\r\nBody.\r\n"
        );
        let listed_after = s
            .list()
            .into_iter()
            .find(|e| e.id == id)
            .unwrap()
            .meta
            .modified;
        assert_eq!(listed_after, listed_before, "Edited did not move");
        assert!(s.set_note_id(&id, None).unwrap());
        let (_, now) = only_md(&lib);
        assert_eq!(now, "---\r\n# keep me\r\ntags: [x]\r\n---\r\n\r\nBody.\r\n");

        // BOM and no final newline.
        let (lib, mut s) = lib_with("note-id-bom", &[("Note.md", "\u{feff}# T\n\nBody")]);
        let id = id_of(&mut s, "Note.md");
        assert!(
            s.set_note_id(&id, Some("01ARZ3NDEKTSV4RRFFQ69G5FAV"))
                .unwrap()
        );
        let (_, now) = only_md(&lib);
        assert!(now.starts_with('\u{feff}'), "{now:?}");
        assert!(now.ends_with("Body"), "{now:?}");
        assert!(
            now.contains("delu-id: 01ARZ3NDEKTSV4RRFFQ69G5FAV"),
            "{now:?}"
        );

        // Foreign id: ours goes beside it; removal takes only ours.
        let foreign = "---\nid: project-x\n---\nBody\n";
        let (lib, mut s) = lib_with("note-id-foreign", &[("Note.md", foreign)]);
        let id = id_of(&mut s, "Note.md");
        assert!(
            s.set_note_id(&id, Some("01ARZ3NDEKTSV4RRFFQ69G5FAV"))
                .unwrap()
        );
        let (_, now) = only_md(&lib);
        assert!(now.contains("\nid: project-x\n"), "{now:?}");
        assert!(
            now.contains("\ndelu-id: 01ARZ3NDEKTSV4RRFFQ69G5FAV\n"),
            "{now:?}"
        );
        assert!(s.set_note_id(&id, None).unwrap());
        let (_, now) = only_md(&lib);
        assert_eq!(now, foreign);
        assert!(
            !s.set_note_id(&id, None).unwrap(),
            "nothing of ours to remove"
        );

        // Frontmatter that does not parse (unclosed fence): left alone.
        let broken = "---\nid: project-x\n\nBody without a closing fence\n";
        let (lib, mut s) = lib_with("note-id-broken", &[("Note.md", broken)]);
        let id = id_of(&mut s, "Note.md");
        assert!(
            !s.set_note_id(&id, Some("01ARZ3NDEKTSV4RRFFQ69G5FAV"))
                .unwrap()
        );
        assert!(!s.set_note_id(&id, None).unwrap());
        let (_, now) = only_md(&lib);
        assert_eq!(now, broken);
    }

    /// Left alone: a symlink (target untouched, link intact), a read-only
    /// file, a duplicated `delu-id:` key; a block-scalar author `id:` is
    /// never touched (ours is beside it, removal takes only ours).
    #[test]
    fn set_note_id_leaves_symlinks_readonly_and_duplicate_keys_alone() {
        // Block-scalar author id.
        let folded = "---\nid: >\n  folded author value\n---\nBody\n";
        let (lib, mut s) = lib_with("note-id-block", &[("Note.md", folded)]);
        let id = id_of(&mut s, "Note.md");
        assert!(
            s.set_note_id(&id, Some("01ARZ3NDEKTSV4RRFFQ69G5FAV"))
                .unwrap()
        );
        let (_, now) = only_md(&lib);
        assert!(now.contains("id: >\n  folded author value\n"), "{now:?}");
        assert!(
            now.contains("delu-id: 01ARZ3NDEKTSV4RRFFQ69G5FAV"),
            "{now:?}"
        );
        assert!(s.set_note_id(&id, None).unwrap());
        assert_eq!(only_md(&lib).1, folded);

        // Duplicate delu-id keys.
        let dup = "---\ndelu-id: 01ARZ3NDEKTSV4RRFFQ69G5FAV\ndelu-id: 01ARZ3NDEKTSV4RRFFQ69G5FAV\n---\nBody\n";
        let (lib, mut s) = lib_with("note-id-dup", &[("Note.md", dup)]);
        let id = id_of(&mut s, "Note.md");
        assert!(
            !s.set_note_id(&id, Some("01BX6F3KP00000000000000000"))
                .unwrap()
        );
        assert!(!s.set_note_id(&id, None).unwrap());
        assert_eq!(only_md(&lib).1, dup);

        // Read-only file.
        let (lib, mut s) = lib_with("note-id-ro", &[("Note.md", "Body\n")]);
        let id = id_of(&mut s, "Note.md");
        let (file, _) = only_md(&lib);
        let path = lib.0.join(&file);
        let mut guard = PermGuard::new();
        guard.freeze(&path, 0o444);
        assert!(
            !s.set_note_id(&id, Some("01ARZ3NDEKTSV4RRFFQ69G5FAV"))
                .unwrap()
        );
        assert_eq!(only_md(&lib).1, "Body\n");
        guard.thaw();

        // Symlink: target untouched, link intact.
        let (lib, mut s) = lib_with("note-id-link", &[("Note.md", "Body\n")]);
        let id = id_of(&mut s, "Note.md");
        let (file, _) = only_md(&lib);
        let path = lib.0.join(&file);
        let target = lib.0.join("elsewhere.md");
        std::fs::write(&target, "Target body\n").unwrap();
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(&target, &path).unwrap();
        assert!(
            !s.set_note_id(&id, Some("01ARZ3NDEKTSV4RRFFQ69G5FAV"))
                .unwrap()
        );
        assert!(path.symlink_metadata().unwrap().file_type().is_symlink());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "Target body\n");
    }

    /// Own saves match the written stamp (no read needed to know), an
    /// outside edit does not; the parsed cache holds each note's
    /// `delu-id:` from its last parse.
    #[test]
    fn written_stamp_and_cached_note_id_track_saves_and_outside_edits() {
        let (_lib, mut s) = lib_with(
            "stamp-match",
            &[(
                "Note.md",
                "---\ndelu-id: 01ARZ3NDEKTSV4RRFFQ69G5FAV\n---\nBody.\n",
            )],
        );
        let id = id_of(&mut s, "Note.md");
        s.list();
        assert_eq!(
            s.cached_note_id(&id),
            Some(Some("01ARZ3NDEKTSV4RRFFQ69G5FAV".to_string()))
        );
        // Our own save (what an autosave does) matches the stamp.
        s.load_for_edit(&id, false).unwrap();
        let typed = crate::markdown::parse_file(
            "---\ndelu-id: 01ARZ3NDEKTSV4RRFFQ69G5FAV\n---\nBody, typed by an autosave.\n",
            "Note",
            None,
        );
        s.save_editor(&id, &typed).unwrap();
        assert!(s.written_stamp_matches(&id), "own save matches");
        // An outside edit does not.
        std::fs::write(s.path(&id), "Outside words, longer than before.\n").unwrap();
        assert!(!s.written_stamp_matches(&id), "outside edit differs");
    }

    /// `My Post.md` with `title: My Post` (Obsidian, Hugo, Jekyll): a rename leaves the key.
    #[test]
    fn a_title_key_that_the_name_could_hold_is_the_authors_and_survives_a_rename() {
        let text = "---\ntitle: My Post\n---\n\nBody.\n";
        let (lib, mut s) = lib_with("author-same", &[("My Post.md", text)]);
        let id = id_of(&mut s, "My Post.md");
        s.rename(&id, "Other").unwrap();
        let (name, now) = only_md(&lib);
        assert_eq!(name, "Other.md");
        assert_eq!(now, text);
    }

    /// Undo before the file followed the title leaves the file as it was.
    #[test]
    fn a_title_typed_and_taken_back_before_the_rename_leaves_no_key() {
        let text = "Body.\n";
        let (lib, mut s) = lib_with("undo-deferred", &[("Note.md", text)]);
        let id = id_of(&mut s, "Note.md");
        let mut d = s.load_for_edit(&id, false).unwrap();
        d.title = crate::model::RichText::plain("Note?");
        s.save_editor_naming_later(&id, &d).unwrap();
        assert!(
            only_md(&lib).1.contains("title: "),
            "the title is kept at once"
        );
        d.title = crate::model::RichText::plain("Note");
        s.save_editor_naming_later(&id, &d).unwrap();
        assert_eq!(only_md(&lib), ("Note.md".to_string(), text.to_string()));
    }

    /// A CRLF page with a blank line first: the block is written with CRLF and goes without a trace.
    #[test]
    fn a_title_key_keeps_the_files_line_endings_and_its_blank_lines() {
        let text = "\r\nHello\r\n";
        let (lib, mut s) = lib_with("crlf-key", &[("Note.md", text)]);
        let id = id_of(&mut s, "Note.md");
        let mut d = s.load_for_edit(&id, false).unwrap();
        d.title = crate::model::RichText::plain("Note?");
        s.save(&id, &d).unwrap();
        let (_, now) = only_md(&lib);
        assert!(now.starts_with("---\r\ntitle: "), "{now:?}");
        assert!(
            !now.replace("\r\n", "").contains('\n'),
            "only CRLF: {now:?}"
        );
        let mut d = s.load_for_edit(&id, false).unwrap();
        assert_eq!(d.title.text, "Note?");
        d.title = crate::model::RichText::plain("Note？");
        s.save(&id, &d).unwrap();
        let (name, now) = only_md(&lib);
        assert_eq!(name, "Note？.md");
        assert_eq!(now, text);
    }

    /// A block closed by `...` is one block: the key goes into it, no second block above it.
    #[test]
    fn a_title_key_goes_into_a_block_closed_by_dots() {
        let text = "---\nauthor: x\n...\n\nBody.\n";
        let (lib, mut s) = lib_with("dots-key", &[("Note.md", text)]);
        let id = id_of(&mut s, "Note.md");
        let mut d = s.load_for_edit(&id, false).unwrap();
        d.title = crate::model::RichText::plain("Note?");
        s.save(&id, &d).unwrap();
        let (_, now) = only_md(&lib);
        assert_eq!(now.matches("---").count(), 1, "{now:?}");
        assert!(now.starts_with("---\nauthor: x\ntitle: "), "{now:?}");
        assert_eq!(
            crate::markdown::front_matter(text).0,
            "---\nauthor: x\n...\n\n"
        );
    }

    #[test]
    fn a_title_key_that_is_not_the_files_name_is_not_its_title() {
        // a blog post's own `title:` has nothing to do with the name it was saved under
        let d = crate::markdown::parse_file("---\ntitle: My Post\n---\nText\n", "draft-3", None);
        assert_eq!(d.title.text, "draft-3");
        // and a title the name was cut from is kept whole, also after a rename of the file
        let long = "x".repeat(300);
        let text = format!("---\ntitle: {long}\n---\nText\n");
        let stem = file_name_for(&long);
        assert_eq!(
            crate::markdown::parse_file(&text, &stem, None).title.text,
            long
        );
        assert_eq!(
            crate::markdown::parse_file(&text, &format!("{stem} (2)"), None)
                .title
                .text,
            long
        );
        assert_eq!(
            crate::markdown::parse_file(&text, "Renamed by hand", None)
                .title
                .text,
            "Renamed by hand"
        );
    }

    #[test]
    fn markdown_documents_stay_markdown() {
        let lib = Lib::new("markdown");
        let mut s = lib.open();
        let mut d = crate::markdown::parse_file("Hello *there*\n", "Note", None);
        let id = s.create_markdown(&d, "---\na: 1\n---\n").unwrap();
        let file = lib.0.join("Note.md");
        assert_eq!(
            crate::vfs::read_to_string(&file).unwrap(),
            "---\na: 1\n---\nHello *there*\n"
        );
        let e = s.list().into_iter().find(|e| e.id == id).unwrap();
        assert!(e.meta.markdown);
        assert_eq!(e.title, "Note");
        // Saving rewrites the body only; the front matter stays.
        let mut loaded = s.load_for_edit(&id, false).unwrap();
        loaded.blocks.push(crate::model::Block::text("more"));
        s.save(&id, &loaded).unwrap();
        assert_eq!(
            crate::vfs::read_to_string(&file).unwrap(),
            "---\na: 1\n---\nHello *there*\n\nmore\n"
        );
        // A title change is the file's name, not its contents.
        d = s.load(&id).unwrap();
        d.title = crate::model::RichText::plain("Renamed");
        s.save(&id, &d).unwrap();
        assert_eq!(s.load(&id).unwrap().title.text, "Renamed");
        let file = lib.0.join("Renamed.md");
        assert!(!lib.0.join("Note.md").fs_exists());
        assert!(
            !crate::vfs::read_to_string(&file)
                .unwrap()
                .contains("Renamed")
        );
        // Through the 回收站 and back as Markdown.
        s.delete(&id, None).unwrap();
        assert!(
            lib.0
                .join(".delu/library/trash")
                .join(format!("{id}.md"))
                .fs_is_file()
        );
        assert_eq!(s.list_trash()[0].title, "Renamed");
        s.restore(&id).unwrap();
        assert!(file.fs_is_file());
        assert_eq!(s.load(&id).unwrap().title.text, "Renamed");
    }

    /// Copies and rescued notes are Markdown, which Delu reads; one from an old-format note
    /// keeps that format only when Markdown would drop some of it.
    #[test]
    fn copies_of_a_note_are_markdown_unless_that_would_lose_something() {
        let lib = Lib::new("copies");
        let mut s = lib.open();
        let mut plain = doc("Plain");
        plain.blocks = vec![crate::model::Block::text("words")];
        let mut right = doc("Right");
        let mut block = crate::model::Block::text("words");
        block.align = crate::model::Align::Right;
        right.blocks = vec![block];
        let a = s.create_from(&plain).unwrap();
        let b = s.create_from(&right).unwrap();
        let rel = |s: &Store, id: &str| s.index[id].rel.clone();

        let copy = s.duplicate(&a, "Plain two").unwrap();
        assert_eq!(rel(&s, &copy), "Plain two.md");
        let copy = s.duplicate(&b, "Right two").unwrap();
        assert_eq!(rel(&s, &copy), "Right two.xml");

        let outside = Lib::new("copies-outside");
        crate::vfs::create_dir_all(&outside.0).unwrap();
        let file = outside.0.join("in.xml");
        std::fs::write(&file, docxml::serialize(&doc("Imported"))).unwrap();
        let imported = s.import(&file).unwrap();
        assert_eq!(rel(&s, &imported), "Imported.md");

        let child = s.create_child(&a, &Document::default(), true).unwrap();
        assert!(rel(&s, &child).ends_with(".md"), "{}", rel(&s, &child));

        let md = s.create_markdown(&doc("Note"), "").unwrap();
        s.recover_later_for(&md, &s.load(&md).unwrap()).unwrap();
        s.recover_later_for(&b, &s.load(&b).unwrap()).unwrap();
        drop(s);
        let mut s = lib.open();
        let mut rels: Vec<String> = s.list().into_iter().map(|e| e.meta.rel).collect();
        rels.retain(|r| r.contains("recovered copy"));
        rels.sort();
        assert_eq!(
            rels,
            ["Note (recovered copy).md", "Right (recovered copy).xml"]
        );
    }

    /// 转换为 Markdown and back: same id, folder, settings; the file before
    /// in the 回收站 and in the history; a taken name numbered, except for a
    /// folder's own page.
    #[test]
    fn convert_between_markdown_and_docxml() {
        let lib = Lib::new("convert");
        let mut s = lib.open();
        let work = s.create_folder("工作", None).unwrap();
        let mut d = doc("周报");
        d.blocks = vec![crate::model::Block::text("正文 one")];
        let id = s.create_from_in(&d, Some(&work)).unwrap();
        s.set_pinned(&id, true).unwrap();
        let mention = s.create_from(&linking("乙", &[(&id, "周报")])).unwrap();
        s.list();
        s.convert(&id, true).unwrap();
        assert!(
            lib.0.join("工作/周报.md").fs_is_file() && !lib.0.join("工作/周报.xml").fs_exists()
        );
        // Mentions of it follow it to the new file.
        assert!(
            crate::vfs::read_to_string(s.abs("乙.xml"))
                .unwrap()
                .contains("href=\"工作/周报.md\"")
        );
        assert!(
            s.list()
                .into_iter()
                .find(|e| e.id == mention)
                .unwrap()
                .links
                .iter()
                .any(|l| l.target == id)
        );
        assert_eq!(
            crate::vfs::read_to_string(lib.0.join("工作/周报.md")).unwrap(),
            "正文 one\n"
        );
        let e = s.list().into_iter().find(|e| e.id == id).unwrap();
        assert!(e.meta.markdown && e.meta.pinned);
        assert_eq!(
            (e.title.as_str(), e.meta.parent.as_deref()),
            ("周报", Some(work.as_str()))
        );
        let trash = s.list_trash();
        assert_eq!((trash.len(), trash[0].title.as_str()), (1, "周报"));
        // The DocxXML version still opens as what it was.
        let v = s.versions(&id);
        assert!(v[0].name.ends_with(".xml"));
        assert_eq!(
            s.version_document(&id, &v[0].name).unwrap().blocks[0]
                .text
                .text,
            "正文 one"
        );
        // Back, beside a 周报.xml made meanwhile: numbered.
        s.create_from_in(&doc("周报"), Some(&work)).unwrap();
        s.convert(&id, false).unwrap();
        assert!(
            lib.0.join("工作/周报 (2).xml").fs_is_file() && !lib.0.join("工作/周报.md").fs_exists()
        );
        let back = s.load(&id).unwrap();
        assert_eq!(
            (back.title.text.as_str(), back.blocks[0].text.text.as_str()),
            ("周报", "正文 one")
        );
        assert_eq!(s.list_trash().len(), 2);
        // The old file comes back from the 回收站 as a page of its own (the
        // .md one: both old files are titled 周报).
        let md = s
            .list_trash()
            .into_iter()
            .find(|t| {
                lib.0
                    .join(format!(".delu/library/trash/{}.md", t.id))
                    .fs_is_file()
            })
            .map(|t| t.id)
            .unwrap();
        s.restore(&md).unwrap();
        assert!(lib.0.join("工作/周报.md").fs_is_file());
        // A folder's 正文 stays DocxXML: as Markdown it would be a page of its own.
        let own = s.create_from_in(&doc("工作"), Some(&work)).unwrap();
        s.list();
        assert_eq!(s.note_of(&work).as_deref(), Some(own.as_str()));
        assert!(s.convert(&own, true).is_err());
        assert!(
            lib.0.join("工作/工作.xml").fs_is_file() && !lib.0.join("工作/工作.md").fs_exists()
        );
        assert_eq!(s.note_of(&work).as_deref(), Some(own.as_str()));
    }

    /// Into a folder outside a batch (a 本机文件 dragged onto a sidebar folder):
    /// placing it takes the write lock again, which must not wait on itself.
    #[test]
    fn creating_into_a_folder_outside_a_batch() {
        let lib = Lib::new("create-into");
        let mut s = lib.open();
        let folder = s.create_folder("Notes", None).unwrap();
        let (_, doc) = s.create().unwrap();
        let md = s.create_markdown_in(&doc, "", Some(&folder)).unwrap();
        let xml = s.create_from_in(&doc, Some(&folder)).unwrap();
        for id in [md, xml] {
            assert_eq!(
                s.list()
                    .into_iter()
                    .find(|e| e.id == id)
                    .unwrap()
                    .meta
                    .parent
                    .as_deref(),
                Some(folder.as_str())
            );
        }
    }

    /// A Markdown note made from the text it was read from (an import) is that text: the
    /// writer's bullet marks, numbering, line endings, byte order mark and front matter stay;
    /// a note made new is written as ever.
    #[test]
    fn a_markdown_note_made_from_its_source_keeps_it() {
        let lib = Lib::new("md-from-source");
        let mut s = lib.open();
        let source = "\u{feff}---\r\ntags:   [a]\r\n---\r\n\r\n* odd\r\n* bullets\r\n\r\n1) one\r\n2) two\r\n";
        let doc = crate::markdown::parse_file(source, "Note", None);
        let id = s.create_markdown(&doc, source).unwrap();
        let on_disk = crate::vfs::read(s.file_path(&id).unwrap()).unwrap();
        assert_eq!(String::from_utf8(on_disk).unwrap(), source);
        // Made new, with no source: the canonical writing.
        let (_, blank) = s.create().unwrap();
        let fresh = s.create_markdown(&blank, "").unwrap();
        assert!(s.file_path(&fresh).unwrap().fs_exists());
    }

    /// Obsidian's `![[picture.png]]` in a Markdown document — one in the
    /// library or a 本机文件 — shows as the picture, and saving writes it as it was.
    #[test]
    fn wiki_embeds_show_as_pictures_and_stay_written() {
        let lib = Lib::new("wiki-embeds");
        let mut s = lib.open();
        let outside = crate::test_dir::test_dir("fdl-vault");
        let md = "# Embeds\n\n![[red.png]]\n\n![[red.png|300]]\n\n![[pics/green.png]]\n\n![[blue.png]]\n\n![[Other]]\n\nend\n";
        for v in [lib.0.join("vault"), outside.clone()] {
            for d in [".obsidian", "attachments", "pics", "notes/deep"] {
                crate::vfs::create_dir_all(v.join(d)).unwrap();
            }
            crate::vfs::write(
                v.join(".obsidian/app.json"),
                r#"{"attachmentFolderPath":"attachments"}"#,
            )
            .unwrap();
            for f in [
                "attachments/red.png",
                "pics/green.png",
                "notes/deep/blue.png",
            ] {
                crate::vfs::write(v.join(f), b"png").unwrap();
            }
            crate::vfs::write(v.join("notes/Embeds.md"), md).unwrap();
        }
        let in_lib = s
            .list()
            .into_iter()
            .find(|e| e.meta.rel == "vault/notes/Embeds.md")
            .unwrap()
            .id;
        let local = s.open_local(&outside.join("notes/Embeds.md")).unwrap();
        let real = |p: &Path| p.fs_canonicalize().unwrap();
        for (id, v) in [
            (in_lib, lib.0.join("vault")),
            (local.clone(), outside.clone()),
        ] {
            let mut doc = s.load_for_edit(&id, false).unwrap();
            let pics: Vec<(PathBuf, Option<f32>)> = doc
                .blocks
                .iter()
                .filter_map(|b| match &b.kind {
                    crate::model::BlockKind::Image { src, width, .. } => {
                        Some((real(Path::new(src)), *width))
                    }
                    _ => None,
                })
                .collect();
            let (red, green, blue) = (
                real(&v.join("attachments/red.png")),
                real(&v.join("pics/green.png")),
                real(&v.join("notes/deep/blue.png")),
            );
            assert_eq!(
                pics,
                vec![
                    (red.clone(), None),
                    (red, Some(300.)),
                    (green, None),
                    (blue, None)
                ]
            );
            // `![[Other]]` embeds a note, not a picture: it reads as a link to the note, written back as it was.
            assert!(doc.blocks.iter().any(|b| {
                b.text.text == "Other"
                    && b.text
                        .spans()
                        .any(|(_, m)| m.link.as_deref() == Some("delu-wiki:!Other"))
            }));
            let file = v.join("notes/Embeds.md");
            s.save(&id, &doc).unwrap();
            assert_eq!(crate::vfs::read_to_string(&file).unwrap(), md);
            *doc.blocks.last_mut().unwrap() = crate::model::Block::text("the end");
            s.save(&id, &doc).unwrap();
            assert_eq!(
                crate::vfs::read_to_string(&file).unwrap(),
                md.replace("\nend\n", "\nthe end\n")
            );
            // A changed picture is written relative to the file's folder, with `/`; a library
            // picture too (beside it for a file outside the library). Never an absolute path.
            if let crate::model::BlockKind::Image { width, .. } = &mut doc.blocks[2].kind {
                *width = Some(120.);
            }
            let asset = Store::assets_in(s.top_dir()).join("pasted.png");
            crate::vfs::create_dir_all(asset.parent().unwrap()).unwrap();
            crate::vfs::write(&asset, b"png").unwrap();
            doc.blocks.push(crate::model::Block::new(
                crate::model::BlockKind::Image {
                    src_kind: "src".into(),
                    src: asset.to_string_lossy().into_owned(),
                    width: None,
                    height: None,
                    caption: None,
                    crop: None,
                },
                Default::default(),
            ));
            s.save(&id, &doc).unwrap();
            let text = crate::vfs::read_to_string(&file).unwrap();
            let want = if id == local {
                md.replace("\nend\n", "\nthe end\n").replace(
                    "![[red.png|300]]",
                    "<img src=\"../attachments/red.png\" width=\"120\">",
                ) + "\n![](Embeds.assets/Embeds-1.png)\n"
            } else {
                // In a vault in the library: linked as the vault links, the pasted one copied where it keeps attachments (#513).
                let name = text
                    .lines()
                    .last()
                    .and_then(|l| l.strip_prefix("![[Pasted image "))
                    .and_then(|l| l.strip_suffix(".png]]"))
                    .unwrap_or_default();
                assert!(
                    name.len() == 14
                        && v.join(format!("attachments/Pasted image {name}.png"))
                            .fs_is_file(),
                    "{text}"
                );
                md.replace("\nend\n", "\nthe end\n")
                    .replace("![[red.png|300]]", "![[red.png|120]]")
                    + &format!("\n![[Pasted image {name}.png]]\n")
            };
            assert_eq!(text, want);
            // Read back, the same pictures.
            let back = s.load_for_edit(&id, false).unwrap();
            let srcs: Vec<PathBuf> = back
                .blocks
                .iter()
                .filter_map(|b| match &b.kind {
                    crate::model::BlockKind::Image { src, .. } => Some(real(Path::new(src))),
                    _ => None,
                })
                .collect();
            assert_eq!(srcs.len(), 5);
            assert_eq!(srcs[1], real(&v.join("attachments/red.png")));
            if id != local {
                assert_eq!(srcs[4].parent().unwrap(), real(&v.join("attachments")));
            }
        }
    }

    /// A file card's address is the one the note's own file writes, from the note's folder.
    #[test]
    fn a_files_address_is_written_from_the_notes_folder() {
        use crate::model::{FileBlock, FileView, InlineDocLink, InlineKind};
        let lib = Lib::new("object-address");
        let mut s = lib.open();
        let (id, _) = s.create().unwrap();
        let src = lib.0.join(".assets/files/u/my c.pdf");
        let file = InlineKind::File(FileBlock {
            src_kind: "path".into(),
            src: src.to_string_lossy().into_owned(),
            name: "my c.pdf".into(),
            view: FileView::Card,
        });
        assert_eq!(
            s.object_address(&id, &file).as_deref(),
            Some(".assets/files/u/my%20c.pdf")
        );
        let gone = InlineKind::DocLink(InlineDocLink {
            id: "nothing".into(),
            title: "Gone".into(),
        });
        assert_eq!(s.object_address(&id, &gone), None);
    }

    #[test]
    fn a_hand_written_markdown_file_joins_the_library() {
        let lib = Lib::new("hand-written");
        let mut s = lib.open();
        let (id, doc) = s.create().unwrap();
        let before = Store::shape_at(&lib.0);
        s.save(&id, &doc).unwrap();
        assert_eq!(
            before,
            Store::shape_at(&lib.0),
            "saving is not a change of shape"
        );
        crate::vfs::write(lib.0.join("model.md"), "# Written by a model\n").unwrap();
        assert_ne!(before, Store::shape_at(&lib.0), "a new file is");
        let e = s
            .list()
            .into_iter()
            .find(|e| e.meta.rel == "model.md")
            .unwrap();
        assert!(e.meta.markdown);
        assert!(e.body.contains("Written by a model"), "{:?}", e.body);
    }

    #[test]
    fn folder_poll_follows_external_changes_and_ignore_rules() {
        let lib = Lib::new("poll-shape");
        let _store = lib.open();
        let dir = lib.0.join("nested");
        let mut folder = FolderShape::default();
        let mut poll = || {
            let shape = folder.poll(&lib.0);
            assert_eq!(shape, Store::shape_at(&lib.0));
            shape
        };
        crate::vfs::create_dir_all(&dir).unwrap();
        // Not a note: the folder shows nothing (one with nothing at all in it would show, #493).
        crate::vfs::write(dir.join("readme.txt"), "x").unwrap();
        let empty = poll();
        assert_eq!(poll(), empty);
        let note = dir.join("one.md");
        crate::vfs::write(&note, "first").unwrap();
        let one = poll();
        assert_ne!(one, empty);
        crate::vfs::write(&note, "edited").unwrap();
        assert_eq!(poll(), one);
        crate::vfs::rename(note, dir.join("two.md")).unwrap();
        let two = poll();
        assert_ne!(two, one);
        let ignore = dir.join(".gitignore");
        crate::vfs::write(&ignore, "two.md").unwrap();
        assert_eq!(poll(), empty);
        crate::vfs::write(ignore, "one.md").unwrap();
        assert_eq!(poll(), two);
        let info = dir.join(".git/info");
        crate::vfs::create_dir_all(&info).unwrap();
        assert_eq!(poll(), two);
        crate::vfs::write(info.join("exclude"), "two.md").unwrap();
        assert_eq!(poll(), empty);
        crate::vfs::remove_file(info.join("exclude")).unwrap();
        assert_eq!(poll(), two);
        crate::vfs::remove_file(dir.join("two.md")).unwrap();
        assert_eq!(poll(), empty);
    }

    /// H1: a local Markdown file's editor save refuses over an outside change
    /// like any other note's (it pins the old silent overwrite); the caller
    /// merges instead, and both texts survive in the merged file.
    #[test]
    fn markdown_editor_uses_the_last_saved_body() {
        let lib = Lib::new("markdown-external-save");
        let mut s = lib.open();
        let file = lib.0.join("note.md");
        crate::vfs::write(&file, "original\n").unwrap();
        let id = s.open_local(&file).unwrap();
        let mut editor = s.load_for_edit(&id, false).unwrap();
        editor.blocks = vec![crate::model::Block::text("from the editor")];
        crate::vfs::write(&file, "from another app\n").unwrap();
        let err = s.save_editor(&id, &editor).unwrap_err();
        assert!(err.downcast_ref::<ChangedOnDisk>().is_some(), "{err:?}");
        assert_eq!(
            crate::vfs::read_to_string(&file).unwrap(),
            "from another app\n"
        );
        let ours = s.editor_text(&id, &editor).unwrap();
        let merged = delu_sync::merge_markdown(
            "original\n",
            &ours,
            "from another app\n",
            ("Delupad", "outside"),
        )
        .text;
        s.adopt_merged(&id, &merged, "from another app\n").unwrap();
        let landed = crate::vfs::read_to_string(&file).unwrap();
        assert!(landed.contains("from the editor"), "{landed}");
        assert!(landed.contains("from another app"), "{landed}");
        assert!(s.refresh_external(&id).unwrap().is_none());
        crate::vfs::write(&file, "saved after the editor\n").unwrap();
        let refreshed = s.refresh_external(&id).unwrap().unwrap();
        assert_eq!(refreshed.blocks[0].text.text, "saved after the editor");
        assert!(s.refresh_external(&id).unwrap().is_none());
    }

    /// Blank lines and spaces typed in a page come back as typed after a
    /// save, the check made when the window comes forward (nothing to take in:
    /// the file is what this editor wrote) and reading the file again.
    #[test]
    fn blank_lines_and_spaces_survive_a_save_and_a_read() {
        let lib = Lib::new("blank-lines");
        let mut s = lib.open();
        let texts = [
            "first",
            "",
            "",
            "   ",
            "   leading",
            "middle   and end   ",
            "\u{a0}",
            "two<br>lines\n\nand a gap",
            "last",
        ];
        let typed = |d: &Document| {
            d.blocks
                .iter()
                .map(|b| b.text.text.clone())
                .collect::<Vec<_>>()
        };
        let md = s
            .create_markdown(&crate::markdown::parse_file("first\n", "Note", None), "")
            .unwrap();
        let xml = s
            .create_from(&Document {
                title: crate::model::RichText::plain("Page"),
                blocks: vec![crate::model::Block::text("first")],
                ..Default::default()
            })
            .unwrap();
        for id in [md, xml] {
            let mut doc = s.load_for_edit(&id, false).unwrap();
            doc.blocks = texts.iter().map(|t| crate::model::Block::text(t)).collect();
            s.save_editor(&id, &doc).unwrap();
            assert!(
                s.refresh_external(&id).unwrap().is_none(),
                "its own save is not another program's"
            );
            let back = s.load_for_edit(&id, false).unwrap();
            assert_eq!(typed(&back), texts, "{}", s.read_doc_text(&id).unwrap());
            // Saving what was read writes nothing new.
            let disk = s.read_doc_text(&id).unwrap();
            s.save_editor(&id, &back).unwrap();
            assert_eq!(s.read_doc_text(&id).unwrap(), disk);
            assert!(s.refresh_external(&id).unwrap().is_none());
        }
    }

    #[test]
    fn a_clean_editor_takes_in_another_programs_save() {
        let lib = Lib::new("xml-external-save");
        let mut s = lib.open();
        let id = s
            .create_from(&Document {
                title: crate::model::RichText::plain("Plan"),
                blocks: vec![crate::model::Block::text("first")],
                ..Default::default()
            })
            .unwrap();
        s.load_for_edit(&id, false).unwrap();
        assert!(s.refresh_external(&id).unwrap().is_none());
        // `delu` (another Store on the same folder) saves the document.
        let mut cli = Store::open_for_tools(lib.0.clone()).unwrap();
        cli.list();
        let mut doc = cli.load(&id).unwrap();
        doc.blocks.push(crate::model::Block::text("from the CLI"));
        cli.save(&id, &doc).unwrap();
        let fresh = s.refresh_external(&id).unwrap().unwrap();
        assert_eq!(fresh.blocks.last().unwrap().text.text, "from the CLI");
        assert!(s.refresh_external(&id).unwrap().is_none());
        // Saving the taken-in version is not a conflict.
        s.save(&id, &fresh).unwrap();
    }

    /// The file's creation time where this system keeps one, in unix seconds.
    fn made_of(p: &Path) -> Option<u64> {
        std::fs::metadata(p)
            .ok()?
            .created()
            .ok()?
            .duration_since(UNIX_EPOCH)
            .ok()
            .map(|d| d.as_secs())
    }

    #[test]
    fn files_found_in_place_keep_their_times() {
        let lib = Lib::new("found-times");
        let mut s = lib.open();
        // Put in the folder by hand (the Finder, Obsidian): last changed long ago, or later than made.
        let (then, later) = (1_600_000_000, now() + 86_400);
        crate::vfs::create_dir_all(lib.0.join("notes")).unwrap();
        for (rel, t) in [("old.md", then), ("notes/later.md", later)] {
            crate::vfs::write(lib.0.join(rel), "body\n").unwrap();
            crate::vfs::set_modified(&lib.0.join(rel), t).unwrap();
        }
        let list = s.list();
        let meta = |title: &str| list.iter().find(|e| e.title == title).unwrap().meta.clone();
        // Made after its last change (as a copy is): the change time is both.
        assert_eq!((meta("old").created, meta("old").modified), (then, then));
        // Made before: when it was made, where the system keeps that (Linux may not).
        let made = made_of(&lib.0.join("notes/later.md"));
        assert_eq!(
            (meta("later").created, meta("later").modified),
            (made.unwrap_or(later), later)
        );
        if cfg!(any(target_os = "macos", windows)) {
            assert!(meta("later").created < later);
        }
        // A folder keeps its change time, as before.
        let folder = list.iter().find(|e| e.meta.folder.is_some()).unwrap();
        assert_eq!(folder.meta.created, folder.meta.modified);
        // Kept: the next look finds the same.
        assert_eq!(
            lib.open()
                .list()
                .iter()
                .find(|e| e.title == "old")
                .unwrap()
                .meta
                .created,
            then
        );
    }

    /// QA 49 A4: a device file that only names a note to pin it has no time of its own. The
    /// file's last change must stand: a missing time is not 1970, and the Pinned page's Edited
    /// column agrees with Today's.
    #[test]
    fn a_pin_without_a_time_keeps_the_files_own() {
        let lib = Lib::new("pin-time");
        crate::vfs::create_dir_all(&lib.0).unwrap();
        crate::vfs::write(lib.0.join("note.md"), "body\n").unwrap();
        let t = 1_700_000_000;
        crate::vfs::set_modified(&lib.0.join("note.md"), t).unwrap();
        crate::vfs::create_dir_all(meta::dir(&lib.0)).unwrap();
        crate::vfs::write(
            meta::dir(&lib.0).join("other.json"),
            serde_json::to_vec(&serde_json::json!({
                "v": 1,
                "device": { "id": "other", "name": "Other" },
                "items": {
                    "pin-1": {
                        "path": ["note.md", 1],
                        "pinned": [true, 1],
                        "pin_order": ["a0", 1]
                    }
                }
            }))
            .unwrap(),
        )
        .unwrap();
        let mut s = lib.open();
        let e = s
            .list()
            .into_iter()
            .find(|e| e.title == "note")
            .expect("the note is listed");
        assert!(e.meta.pinned, "the device file pins it");
        assert_eq!(e.meta.modified, t, "the file's own last change, not 1970");
        assert!(e.meta.created > 0, "and a made time, not 1970");
    }

    /// A folder first met through a note a device file names has its own time from the disk, so
    /// two of them stand newest first, and not as the clock and random ids have it.
    #[cfg(unix)]
    #[test]
    fn folders_met_through_their_notes_keep_their_times() {
        let lib = Lib::new("met-folders");
        // Those of one time stand by name.
        let folders = [
            ("older", 1_600_000_000),
            ("newer", 1_700_000_000),
            ("b", 1_500_000_000),
            ("e", 1_500_000_000),
            ("a", 1_500_000_000),
            ("d", 1_500_000_000),
            ("c", 1_500_000_000),
        ];
        let mut items = serde_json::Map::new();
        for (name, t) in folders {
            let dir = lib.0.join(name);
            crate::vfs::create_dir_all(&dir).unwrap();
            crate::vfs::write(dir.join("note.md"), "body\n").unwrap();
            std::fs::File::open(&dir)
                .unwrap()
                .set_modified(UNIX_EPOCH + std::time::Duration::from_secs(t))
                .unwrap();
            items.insert(
                format!("pin-{name}"),
                serde_json::json!({ "path": [format!("{name}/note.md"), 1], "pinned": [true, 1] }),
            );
        }
        crate::vfs::create_dir_all(meta::dir(&lib.0)).unwrap();
        crate::vfs::write(
            meta::dir(&lib.0).join("other.json"),
            serde_json::to_vec(&serde_json::json!({
                "v": 1,
                "device": { "id": "other", "name": "Other" },
                "items": items
            }))
            .unwrap(),
        )
        .unwrap();
        let mut list = lib.open().list();
        list.retain(|e| e.meta.folder.is_some());
        list.sort_by(|a, b| (a.meta.place(), &a.id).cmp(&(b.meta.place(), &b.id)));
        let met: Vec<(&str, u64)> = list
            .iter()
            .map(|e| (e.title.as_str(), e.meta.modified))
            .collect();
        assert_eq!(
            met[..2],
            [("newer", 1_700_000_000), ("older", 1_600_000_000)]
        );
        let tied: Vec<&str> = met[2..].iter().map(|(name, _)| *name).collect();
        assert_eq!(tied, ["a", "b", "c", "d", "e"]);
    }

    #[test]
    fn a_local_file_opened_in_place_has_its_own_times() {
        let lib = Lib::new("local-times");
        let away = crate::test_dir::test_dir("fdl-local-times");
        let (file, later) = (away.join("later.md"), now() + 86_400);
        crate::vfs::write(&file, "body\n").unwrap();
        crate::vfs::set_modified(&file, later).unwrap();
        let old = away.join("old.md");
        crate::vfs::write(&old, "body\n").unwrap();
        crate::vfs::set_modified(&old, 1_600_000_000).unwrap();
        let mut s = lib.open();
        let before = now();
        let id = s.open_local(&file).unwrap();
        let m = s.list().into_iter().find(|e| e.id == id).unwrap().meta;
        assert_eq!(
            (m.created, m.modified),
            (made_of(&file).unwrap_or(later), later)
        );
        assert!(m.opened >= before, "opened is when it was opened");
        let id = s.open_local(&old).unwrap();
        let m = s.list().into_iter().find(|e| e.id == id).unwrap().meta;
        assert_eq!((m.created, m.modified), (1_600_000_000, 1_600_000_000));
        // Opened again: only `opened` moves.
        s.open_local(&old).unwrap();
        assert_eq!(
            s.list()
                .into_iter()
                .find(|e| e.id == id)
                .unwrap()
                .meta
                .created,
            1_600_000_000
        );
    }

    /// A Markdown attachment (`.assets/files/<uuid>/<name>`) opened in its own
    /// window is a 本机文件, though it is inside the library: edited where it is,
    /// one id however often it is opened, and never a page of the tree.
    #[test]
    fn an_attachment_opens_in_place() {
        let lib = Lib::new("attachment-in-place");
        let mut s = lib.open();
        let page = s.create().unwrap().0;
        let dir = Store::assets_in(&lib.0).join("files").join("0f0e");
        crate::vfs::create_dir_all(&dir).unwrap();
        let file = dir.join("meeting-notes.md");
        crate::vfs::write(&file, "# Notes\n\nfirst\n").unwrap();
        let id = s.open_local(&file).unwrap();
        assert_eq!(s.open_local(&file).unwrap(), id);
        assert_eq!(
            s.file_path(&id).unwrap().fs_canonicalize().unwrap(),
            file.fs_canonicalize().unwrap()
        );
        let e = s.list().into_iter().find(|e| e.id == id).unwrap();
        assert!(e.meta.local() && e.meta.markdown && e.meta.parent.is_none());
        assert_eq!(e.title, "meeting-notes");
        let mut d = s.load_for_edit(&id, false).unwrap();
        d.blocks.push(crate::model::Block::text("added"));
        s.save(&id, &d).unwrap();
        assert_eq!(
            crate::vfs::read_to_string(&file).unwrap(),
            "# Notes\n\nfirst\n\nadded\n"
        );
        // An attachment, kept out of 本机文件; a title typed in its window changes no name: the
        // page's card still finds the file where it was.
        assert!(e.meta.attachment());
        s.follow_name(&id, "新的标题").unwrap();
        assert!(file.fs_is_file() && !dir.join("新的标题.md").exists());
        assert_eq!(
            s.file_path(&id).unwrap().fs_canonicalize().unwrap(),
            file.fs_canonicalize().unwrap()
        );
        // A Markdown file opened from elsewhere is no attachment, and follows its title as before.
        let outside = lib.0.parent().unwrap().join(format!(
            "{}-outside.md",
            base_name(&lib.0.to_string_lossy())
        ));
        crate::vfs::write(&outside, "x\n").unwrap();
        let o = s.open_local(&outside).unwrap();
        assert!(!s.index[&o].attachment());
        crate::vfs::remove_file(&outside).ok();
        // Reopened: still that one file, beside the page it is attached to.
        drop(s);
        let mut s = lib.open();
        assert_eq!(s.open_local(&file).unwrap(), id);
        let ids: Vec<String> = s.list().into_iter().map(|e| e.id).collect();
        assert_eq!(ids.len(), 2);
        assert!(ids.contains(&page) && ids.contains(&id));
        crate::vfs::remove_dir_all(&lib.0).unwrap();
    }

    #[test]
    fn local_files_are_edited_in_place_and_never_trashed() {
        let lib = Lib::new("local");
        let dir = lib.0.join("outside");
        crate::vfs::create_dir_all(&dir).unwrap();
        let file = dir.join("todo.md");
        crate::vfs::write(&file, "* star bullet\n\n![x](pics/x.png)\n").unwrap();
        let mut s = lib.open();
        let id = s.open_local(&file).unwrap();
        assert_eq!(s.open_local(&file).unwrap(), id);
        let e = s.list().into_iter().find(|e| e.id == id).unwrap();
        assert!(e.meta.local());
        assert_eq!(e.title, "todo");
        let mut d = s.load_for_edit(&id, false).unwrap();
        // Saving untouched content leaves the user's formatting alone.
        s.save(&id, &d).unwrap();
        assert_eq!(
            crate::vfs::read_to_string(&file).unwrap(),
            "* star bullet\n\n![x](pics/x.png)\n"
        );
        d.blocks.push(crate::model::Block::text("added"));
        s.save(&id, &d).unwrap();
        assert_eq!(
            crate::vfs::read_to_string(&file).unwrap(),
            "* star bullet\n\n![x](pics/x.png)\n\nadded\n"
        );
        // Changed elsewhere: not overwritten.
        crate::vfs::write(&file, "edited elsewhere\n").unwrap();
        d.blocks.push(crate::model::Block::text("again"));
        assert!(s.save(&id, &d).is_err());
        assert_eq!(
            crate::vfs::read_to_string(&file).unwrap(),
            "edited elsewhere\n"
        );
        // Renaming renames the file beside it.
        s.rename(&id, "done").unwrap();
        let renamed = dir.fs_canonicalize().unwrap().join("done.md");
        assert!(renamed.fs_is_file() && !file.fs_exists());
        // Removing it from the list keeps the file.
        s.delete(&id, None).unwrap();
        assert!(renamed.fs_is_file());
        assert!(s.list().iter().all(|e| e.id != id));
        assert!(s.list_trash().is_empty());
    }

    /// Images from the library used in a 本机文件 are copied beside it:
    /// pasted ones named after the file, picked ones keeping their name;
    /// autosaves reuse the copies.
    #[test]
    fn local_files_get_their_images_beside_them() {
        let lib = Lib::new("local-images");
        let dir = lib.0.join("outside");
        crate::vfs::create_dir_all(&dir).unwrap();
        let file = dir.join("Plan.md");
        crate::vfs::write(&file, "text\n").unwrap();
        let mut s = lib.open();
        crate::vfs::create_dir_all(lib.0.join(ASSETS)).unwrap();
        let pasted = lib
            .0
            .join(".assets/3e5c9916-7c1f-4f7d-af25-74dd4a8a241e.png");
        let picked = lib.0.join(".assets/1a2b3c4d-截图说明.png");
        crate::vfs::write(&pasted, b"p").unwrap();
        crate::vfs::write(&picked, b"q").unwrap();
        // Something already there keeps its name.
        crate::vfs::create_dir_all(dir.join("Plan.assets")).unwrap();
        crate::vfs::write(dir.join("Plan.assets/Plan-1.png"), b"old").unwrap();
        let id = s.open_local(&file).unwrap();
        let mut d = s.load_for_edit(&id, false).unwrap();
        let image = |src: &std::path::Path| {
            crate::model::Block::new(
                crate::model::BlockKind::Image {
                    src_kind: "src".into(),
                    src: src.to_string_lossy().into(),
                    width: None,
                    height: None,
                    caption: None,
                    crop: None,
                },
                Default::default(),
            )
        };
        d.blocks.push(image(&pasted));
        d.blocks.push(image(&picked));
        s.save(&id, &d).unwrap();
        let text =
            crate::vfs::read_to_string(dir.fs_canonicalize().unwrap().join("Plan.md")).unwrap();
        assert_eq!(
            text,
            "text\n\n![](Plan.assets/Plan-2.png)\n\n![](Plan.assets/截图说明.png)\n"
        );
        assert_eq!(
            crate::vfs::read(dir.join("Plan.assets/Plan-2.png")).unwrap(),
            b"p"
        );
        assert_eq!(
            crate::vfs::read(dir.join("Plan.assets/Plan-1.png")).unwrap(),
            b"old"
        );
        // The next autosave (the editor still points at the library copy) makes no new copy.
        d.blocks.push(crate::model::Block::text("more"));
        s.save(&id, &d).unwrap();
        assert_eq!(
            crate::vfs::read_dir(dir.join("Plan.assets"))
                .unwrap()
                .count(),
            3
        );
        assert!(
            crate::vfs::read_to_string(dir.join("Plan.md"))
                .unwrap()
                .contains("Plan.assets/Plan-2.png")
        );
        // Reopened, the links point at the copies.
        let again = s.load(&id).unwrap();
        assert!(again.blocks.iter().any(|b| matches!(&b.kind, crate::model::BlockKind::Image { src, .. } if src.replace('\\', "/").ends_with("Plan.assets/截图说明.png"))));
    }

    #[test]
    /// Undoing a move checks what it moves, not unrelated stale entries.
    fn markdown_moves_undo() {
        let lib = Lib::new("md-undo");
        let mut s = lib.open();
        let folder = s.create_folder("f", None).unwrap();
        let id = s
            .create_markdown(&crate::markdown::parse_file("x\n", "Note", None), "")
            .unwrap();
        // A page whose parent is gone (in memory only: on disk, where a file
        // is decides its folder).
        let stale = s.create_from(&doc("old")).unwrap();
        s.list();
        s.index.get_mut(&stale).unwrap().parent = Some(uuid::Uuid::new_v4().to_string());
        let journal = s.track_file_changes();
        s.move_in_tree(&id, Some(&folder), None).unwrap();
        let changes = journal.take();
        s.apply_file_history(&changes, false).unwrap();
        assert!(s.index[&id].parent.is_none());
        s.apply_file_history(&changes, true).unwrap();
        assert_eq!(s.index[&id].parent.as_deref(), Some(folder.as_str()));
    }

    /// 手动排序 by dragging on a folder's page (grid, list) or in the sidebar: a page or
    /// folder put before a sibling, folders and documents in one order; one undo puts it
    /// back; another device reads the same order, the moved one's key alone rewritten.
    #[test]
    fn hand_reorder_mixes_folders_and_documents_and_undoes() {
        let lib = Lib::new("hand-reorder");
        let mut s = lib.open();
        let f = s.create_folder("夹", None).unwrap();
        let a = s.create_from_in(&doc("a"), Some(&f)).unwrap();
        let sub = s.create_folder("子夹", Some(&f)).unwrap();
        let b = s.create_from_in(&doc("b"), Some(&f)).unwrap();
        s.move_in_tree(&a, Some(&f), None).unwrap();
        s.move_in_tree(&sub, Some(&f), None).unwrap();
        assert_eq!(
            in_order(&mut s, Some(&f)),
            [b.clone(), a.clone(), sub.clone()]
        );
        // The hand order on disk: each page's fractional key (FORMAT 6).
        let keys = |lib: &Lib| {
            let v = view(lib);
            [&a, &b, &sub].map(|id| {
                v.get(id.as_str())
                    .and_then(|f| f.get("order"))
                    .map(|w| w.0.clone())
            })
        };
        let was = keys(&lib);
        // The folder dropped into the gap before the first document.
        let journal = s.track_file_changes();
        s.move_in_tree(&sub, Some(&f), Some(&b)).unwrap();
        let changes = journal.take();
        assert_eq!(
            in_order(&mut s, Some(&f)),
            [sub.clone(), b.clone(), a.clone()]
        );
        let now = keys(&lib);
        assert_eq!(
            (now[0].clone(), now[1].clone()),
            (was[0].clone(), was[1].clone()),
            "only the moved folder's key changes"
        );
        assert_ne!(now[2], was[2]);
        assert_eq!(
            in_order(&mut lib.open(), Some(&f)),
            [sub.clone(), b.clone(), a.clone()],
            "reopened, the order holds"
        );
        // A document between two others, in the same folder: nothing moves on disk.
        let file = |s: &mut Store, id: &str| s.file_path(id).unwrap();
        let path = file(&mut s, &a);
        s.move_in_tree(&a, Some(&f), Some(&b)).unwrap();
        assert_eq!(
            in_order(&mut s, Some(&f)),
            [sub.clone(), a.clone(), b.clone()]
        );
        assert_eq!(file(&mut s, &a), path);
        // ⌘Z of the folder's move: one record, back where it was.
        s.move_in_tree(&a, Some(&f), None).unwrap();
        s.apply_file_history(&changes, false).unwrap();
        assert_eq!(
            in_order(&mut s, Some(&f)),
            [b.clone(), a.clone(), sub.clone()]
        );
        s.apply_file_history(&changes, true).unwrap();
        assert_eq!(in_order(&mut s, Some(&f)), [sub, b, a]);
    }

    /// Undo puts what moved out of a hand-ordered folder back in its place, and Redo moves it
    /// again, although the places of its siblings were counted anew without it.
    #[test]
    fn undo_puts_moved_notes_back_in_their_places_and_redo_moves_them_again() {
        let lib = Lib::new("undo-places");
        let mut s = lib.open();
        for name in ["A", "B", "C", "D", "E"] {
            crate::vfs::write(lib.0.join(format!("{name}.md")), "x\n").unwrap();
        }
        let dest = s.create_folder("Dest", None).unwrap();
        s.list();
        // Never numbered: Undo gives that back too.
        let first = in_order(&mut s, None);
        let notes: Vec<String> = first.iter().filter(|id| **id != dest).cloned().collect();
        let mut sets: Vec<Vec<String>> = notes.iter().map(|id| vec![id.clone()]).collect();
        sets.push([0, 1, 3].map(|i| notes[i].clone()).to_vec());
        sets.push([4, 2, 1].map(|i| notes[i].clone()).to_vec());
        for moved in sets {
            let mut changes = vec![];
            let was: Vec<_> = moved.iter().map(|id| s.file_state(id)).collect();
            for (id, was) in moved.iter().zip(was) {
                let journal = s.track_file_changes();
                s.move_in_tree(id, Some(&dest), None).unwrap();
                s.list();
                changes.extend(journal.take().into_iter().map(|mut c| {
                    // as before the first of them left
                    c.before = was.clone();
                    c
                }));
            }
            assert_eq!(changes.len(), moved.len());
            for _ in 0..2 {
                assert_eq!(in_order(&mut s, Some(&dest)), moved);
                s.apply_file_history(&changes, false).unwrap();
                assert_eq!(in_order(&mut s, None), first, "{moved:?}");
                assert_eq!(in_order(&mut lib.open(), None), first, "reopened");
                s.apply_file_history(&changes, true).unwrap();
            }
            s.apply_file_history(&changes, false).unwrap();
        }
    }

    /// Orders people already have stay: numbered, half numbered and never numbered libraries
    /// open in the same order as before, and opening them writes nothing. A note never placed
    /// stands by the day it was made, so an edit does not move it.
    #[test]
    fn opening_keeps_every_order_and_numbers_nothing() {
        for numbered in [0, 2, 3] {
            let lib = Lib::new("orders");
            let put = |name: &str, made: u64| {
                let p = lib.0.join(format!("{name}.md"));
                crate::vfs::write(&p, "x\n").unwrap();
                crate::vfs::set_modified(&p, made).unwrap();
            };
            crate::vfs::create_dir_all(&lib.0).unwrap();
            put("A", 1_600_000_001);
            put("B", 1_600_000_002);
            put("C", 1_600_000_003);
            let mut s = lib.open();
            s.list();
            let titled = |s: &mut Store| {
                let mut list = s.list();
                list.sort_by(|a, b| (a.meta.place(), &a.id).cmp(&(b.meta.place(), &b.id)));
                list.iter().map(|e| e.title.clone()).collect::<Vec<_>>()
            };
            let id =
                |s: &mut Store, t: &str| s.list().into_iter().find(|e| e.title == t).unwrap().id;
            // The whole folder placed: A B C.
            if numbered == 3 {
                for t in ["A", "B", "C"] {
                    let note = id(&mut s, t);
                    s.move_in_tree(&note, None, None).unwrap();
                }
                assert_eq!(titled(&mut s), ["A", "B", "C"]);
            }
            // Two placed (A B), then one made since.
            if numbered == 2 {
                let (a, c) = (id(&mut s, "A"), id(&mut s, "C"));
                s.move_in_tree(&a, None, None).unwrap();
                s.move_in_tree(&c, None, Some(&a)).unwrap();
                put("D", 1_600_000_004);
                assert_eq!(titled(&mut s), ["D", "B", "C", "A"]);
            }
            if numbered == 0 {
                assert_eq!(titled(&mut s), ["C", "B", "A"]);
                let a = id(&mut s, "A");
                let doc = s.load(&a).unwrap();
                s.save(&a, &doc).unwrap();
                assert_eq!(titled(&mut s), ["C", "B", "A"], "an edit moves nothing");
            }
            let (order, kept) = (titled(&mut s), view(&lib));
            assert_eq!(titled(&mut lib.open()), order, "{numbered}");
            assert_eq!(view(&lib), kept, "{numbered}: opening wrote nothing");
        }
    }

    /// A settings file from a build that numbered folders on opening still opens.
    #[test]
    fn settings_that_say_folders_were_numbered_still_open() {
        let s: Settings =
            serde_json::from_str(r#"{"home_manual_initialized":true,"home_list":true}"#).unwrap();
        assert!(s.page_list);
    }

    /// Moved beside a namesake, a note or folder is numbered and both are kept; Undo gives it its
    /// own name back, and Redo moves it beside the namesake again.
    #[test]
    fn undo_of_a_move_beside_a_namesake_gives_the_name_back() {
        let lib = Lib::new("undo-numbered");
        let mut s = lib.open();
        for (rel, text) in [
            ("Beta.md", "moved\n"),
            ("Dest/Beta.md", "there\n"),
            ("Box/In.md", "moved\n"),
            ("Dest/Box/In.md", "there\n"),
        ] {
            let p = lib.0.join(rel);
            crate::vfs::create_dir_all(p.parent().unwrap()).unwrap();
            crate::vfs::write(&p, text).unwrap();
        }
        let id = |s: &mut Store, rel: &str| {
            let list = s.list();
            list.into_iter().find(|e| e.meta.rel == rel).unwrap().id
        };
        let dest = id(&mut s, "Dest");
        for (moved, there, file, beside) in [
            ("Beta.md", "Dest/Beta.md", "Beta.md", "Dest/Beta (2).md"),
            ("Box", "Dest/Box/In.md", "Box/In.md", "Dest/Box (2)/In.md"),
        ] {
            let moved = id(&mut s, moved);
            let says = |rel: &str| crate::vfs::read_to_string(lib.0.join(rel)).ok();
            let journal = s.track_file_changes();
            s.move_in_tree(&moved, Some(&dest), None).unwrap();
            let changes = journal.take();
            for redo in [false, true] {
                assert_eq!(says(file), None, "redo {redo}");
                assert_eq!(says(beside).as_deref(), Some("moved\n"), "redo {redo}");
                s.apply_file_history(&changes, false).unwrap();
                assert_eq!(says(file).as_deref(), Some("moved\n"), "redo {redo}");
                assert_eq!(says(beside), None, "redo {redo}");
                assert_eq!(says(there).as_deref(), Some("there\n"), "redo {redo}");
                s.apply_file_history(&changes, true).unwrap();
            }
        }
    }

    #[test]
    fn missing_move_anchor_is_rejected_without_panicking() {
        let lib = Lib::new("missing-move-anchor");
        let mut s = lib.open();
        let id = s.create_from(&doc("moved")).unwrap();
        let anchor = uuid::Uuid::new_v4().to_string();
        let err = s.move_in_tree(&id, None, Some(&anchor)).unwrap_err();
        assert!(err.to_string().contains("The folder changed. Try again."));
    }

    #[test]
    fn failed_lock_never_writes() {
        let lib = Lib::new("lock-failure");
        let mut s = lib.open();
        let id = s.create_from(&doc("original")).unwrap();
        crate::vfs::remove_file(s.lock_path()).unwrap();
        crate::vfs::create_dir(s.lock_path()).unwrap();
        assert!(s.save(&id, &doc("lost")).is_err());
        assert_eq!(s.load(&id).unwrap().title.text, "original");
        assert!(s.create_from(&doc("new")).is_err());
        assert!(s.delete(&id, None).is_err());
        assert_eq!(s.list().len(), 1);
    }

    #[test]
    fn recovery_preserves_both_versions_and_is_consumed_once() {
        let lib = Lib::new("recovery");
        let mut s = lib.open();
        let id = s.create_from(&doc("disk")).unwrap();
        s.recover_later(&doc("unsaved")).unwrap();
        let recovery = s.recovery_dir();
        drop(s);
        let mut s = lib.open();
        assert_eq!(s.load(&id).unwrap().title.text, "disk");
        assert!(
            s.list()
                .iter()
                .any(|e| e.title == "unsaved (recovered copy)")
        );
        assert_eq!(s.list().len(), 2);
        drop(s);
        assert_eq!(lib.open().list().len(), 2);
        crate::vfs::remove_dir_all(recovery).unwrap();
    }

    /// Pause while a batch holds the lock (round-2 review Q3): the recovery
    /// copy is written without the lock, comes back as a separate note
    /// after the process dies inside the batch, never overwrites the
    /// original (even when a newer save lands afterwards), and is
    /// consumed (gone) at that open.
    #[test]
    fn recovery_written_under_the_batch_lock_comes_back_and_never_overwrites() {
        let lib = Lib::new("recovery-busy");
        let mut s = lib.open();
        let id = s.create_from(&doc("disk v1")).unwrap();
        let unsaved = Document {
            title: crate::model::RichText::plain("disk v1"),
            blocks: vec![crate::model::Block::text("unsaved words")],
            ..Default::default()
        };
        s.begin_batch().unwrap();
        let recovery = s.recover_later(&unsaved).unwrap();
        assert!(recovery.is_file(), "recovery copy written under the lock");
        // The process dies inside the batch: no save, store dropped.
        drop(s);
        let mut s = lib.open();
        assert_eq!(
            s.load(&id).unwrap().title.text,
            "disk v1",
            "the original file is untouched by the recovery copy"
        );
        assert!(!recovery.exists(), "the copy is consumed at open");
        let recovered = s
            .list()
            .into_iter()
            .find(|e| e.title == "disk v1 (recovered copy)")
            .expect("the recovered copy came back as its own note");
        assert_eq!(s.load(&recovered.id).unwrap().plain_text(), "unsaved words");
        // A newer save of the original after the recovery still wins there.
        let v2 = Document {
            title: crate::model::RichText::plain("disk v1"),
            blocks: vec![crate::model::Block::text("newer words")],
            ..Default::default()
        };
        s.save(&id, &v2).unwrap();
        assert_eq!(s.load(&id).unwrap().plain_text(), "newer words");
        assert_eq!(
            s.load(&recovered.id).unwrap().plain_text(),
            "unsaved words",
            "the recovered copy keeps its own text"
        );
        drop(s);
        let mut s = lib.open();
        assert_eq!(
            s.list()
                .iter()
                .filter(|e| e.title == "disk v1 (recovered copy)")
                .count(),
            1,
            "consumed once: no second recovered copy at the next open"
        );
        crate::vfs::remove_dir_all(s.recovery_dir()).unwrap();
    }

    /// Round-3 review: one recovery copy per note, replaced not added.
    /// Two per-note copies written under the batch lock leave one file;
    /// after the process dies in the batch, reopening brings back the
    /// original and exactly one copy, holding the latest paused text.
    #[test]
    fn per_note_recovery_copy_is_replaced_and_comes_back_once_after_death() {
        let lib = Lib::new("recovery-per-note");
        let mut s = lib.open();
        let id = s.create_from(&doc("disk")).unwrap();
        let one = Document {
            title: crate::model::RichText::plain("disk"),
            blocks: vec![crate::model::Block::text("unsaved one")],
            ..Default::default()
        };
        let two = Document {
            title: crate::model::RichText::plain("disk"),
            blocks: vec![crate::model::Block::text("unsaved two")],
            ..Default::default()
        };
        s.begin_batch().unwrap();
        let p1 = s.recover_later_for(&id, &one).unwrap();
        let p2 = s.recover_later_for(&id, &two).unwrap();
        assert_eq!(p1, p2, "the per-note copy is replaced, not added");
        let xmls = crate::vfs::read_dir(s.recovery_dir())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.path().extension().is_some_and(|x| x == "xml"))
            .count();
        assert_eq!(xmls, 1, "one recovery copy per note at a time");
        drop(s);
        let mut s = lib.open();
        assert_eq!(s.load(&id).unwrap().title.text, "disk");
        let copies: Vec<_> = s
            .list()
            .into_iter()
            .filter(|e| e.title == "disk (recovered copy)")
            .collect();
        assert_eq!(copies.len(), 1, "exactly one copy comes back");
        assert_eq!(s.load(&copies[0].id).unwrap().plain_text(), "unsaved two");
        crate::vfs::remove_dir_all(s.recovery_dir()).unwrap();
    }

    #[test]
    fn atomic_write_cleans_failed_temporary_files() {
        let lib = Lib::new("atomic-failure");
        crate::vfs::create_dir_all(lib.0.join("target")).unwrap();
        assert!(write_atomic(&lib.0.join("target"), b"new").is_err());
        assert_eq!(crate::vfs::read_dir(&lib.0).unwrap().count(), 1);
    }

    /// A file for a new note is made only where there is none: not over an empty one, one with
    /// words, or one that cannot be read.
    #[test]
    fn a_file_expected_to_be_new_is_never_written_over_another() {
        let lib = Lib::new("expected-new");
        let path = lib.0.join("Untitled.md");
        crate::vfs::create_dir_all(&lib.0).unwrap();
        for there in [b"".as_slice(), b"Written elsewhere.\n"] {
            crate::vfs::write(&path, there).unwrap();
            assert!(write_atomic_checked(&path, b"Mine\n", None).is_err());
            assert_eq!(crate::vfs::read(&path).unwrap(), there);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = |m| {
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(m)).unwrap();
            };
            mode(0o000);
            let written = write_atomic_checked(&path, b"Mine\n", None);
            mode(0o644);
            assert!(written.is_err(), "not read is not absent");
            assert_eq!(crate::vfs::read(&path).unwrap(), b"Written elsewhere.\n");
        }
        crate::vfs::remove_file(&path).unwrap();
        write_atomic_checked(&path, b"Mine\n", None).unwrap();
        assert_eq!(crate::vfs::read(&path).unwrap(), b"Mine\n");
    }

    #[test]
    fn exports_stay_in_library_and_reads_are_bounded() {
        let lib = Lib::new("export");
        let outside = Lib::new("outside");
        crate::vfs::create_dir_all(lib.0.join("assets")).unwrap();
        crate::vfs::create_dir_all(&outside.0).unwrap();
        crate::vfs::write(lib.0.join("assets/good"), b"1234").unwrap();
        crate::vfs::write(outside.0.join("secret"), b"secret").unwrap();
        assert!(export_path_in(&lib.0, "assets/good").is_some());
        assert!(export_path_in(&lib.0, &outside.0.join("secret").to_string_lossy()).is_none());
        let traversal = format!(
            "../{}/secret",
            outside.0.file_name().unwrap().to_string_lossy()
        );
        assert!(export_path_in(&lib.0, &traversal).is_none());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside.0, lib.0.join("assets/link")).unwrap();
            assert!(export_path_in(&lib.0, "assets/link/secret").is_none());
        }
        assert!(read_bounded(&lib.0.join("assets/good"), 3).is_err());
        assert_eq!(
            read_bounded(&lib.0.join("assets/good"), 4).unwrap(),
            b"1234"
        );
    }

    #[test]
    fn save_list_and_reopen() {
        let lib = Lib::new("basic");
        let mut s = lib.open();
        assert!(s.warnings.is_empty());
        let id = s.create_from(&doc("一")).unwrap();
        s.set_pinned(&id, true).unwrap();
        let mut s = lib.open();
        let list = s.list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].title, "一");
        assert!(list[0].meta.pinned);
        assert!(lib.0.join(".delu/library/format.json").fs_is_file());
        // The library holds the note and its own hidden folder, nothing else.
        let names: Vec<String> = crate::vfs::read_dir(&lib.0)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            {
                let mut n = names;
                n.sort();
                n
            },
            [".delu", "一.xml"]
        );
    }

    #[test]
    fn list_cache_survives_a_relaunch() {
        let lib = Lib::new("listcache-disk");
        let mut s = lib.open();
        let a = s.create_from(&doc("一")).unwrap();
        s.create_from(&doc("二")).unwrap();
        assert_eq!(s.list().len(), 2);
        drop(s);
        // A new launch starts with what the last one parsed (#170) …
        let mut s = lib.open();
        assert_eq!(s.parsed.len(), 2);
        s.parsed.entry_mut(&a).unwrap().title = "缓存".into();
        assert!(s.list().iter().any(|e| e.title == "缓存"));
        drop(s);
        // … and drops a cache written by another version.
        let path = parsed_cache_path(&lib.0, &library_key(&lib.0));
        let mut c: ParsedCache = serde_json::from_slice(&crate::vfs::read(&path).unwrap()).unwrap();
        c.version = "0.0.0-0".into();
        crate::vfs::write(&path, serde_json::to_vec(&c).unwrap()).unwrap();
        assert!(lib.open().parsed.is_empty());
    }

    #[test]
    fn list_rereads_only_changed_files() {
        let lib = Lib::new("listcache");
        let mut s = lib.open();
        let a = s.create_from(&doc("一")).unwrap();
        let b = s.create_from(&doc("二")).unwrap();
        assert_eq!(s.list().len(), 2);
        // Another app edits b. a is unchanged on disk, so list keeps what it
        // parsed before (marked here to tell it from a re-read).
        crate::vfs::write(s.path(&b), docxml::serialize(&doc("二改"))).unwrap();
        let ap = s.path(&a);
        let stamp = crate::vfs::metadata(&ap).unwrap().modified().unwrap();
        s.parsed.entry_mut(&a).unwrap().title = "缓存".into();
        assert_eq!(
            crate::vfs::metadata(&ap).unwrap().modified().unwrap(),
            stamp
        );
        let titles = |s: &mut Store| {
            let mut t: Vec<_> = s.list().into_iter().map(|e| e.title).collect();
            t.sort();
            t
        };
        assert_eq!(titles(&mut s), ["二改", "缓存"]);
        // Saving through the store, or deleting the file, is seen too.
        s.save(&a, &doc("一改")).unwrap();
        assert_eq!(titles(&mut s), ["一改", "二改"]);
        crate::vfs::remove_file(s.path(&b)).unwrap();
        assert_eq!(titles(&mut s), ["一改"]);
        assert_eq!(s.parsed.len(), 1);
    }

    #[test]
    fn reopening_after_releasing_baseline_still_detects_conflicts() {
        let lib = Lib::new("released-baseline");
        let mut s = lib.open();
        let id = s.create_from(&doc("initial")).unwrap();
        s.load_for_edit(&id, false).unwrap();
        s.forget_loaded(&id);
        crate::vfs::write(
            s.path(&id),
            docxml::serialize(&doc("external before reopen")),
        )
        .unwrap();
        let reopened = s.load_for_edit(&id, false).unwrap();
        assert_eq!(reopened.title.text, "external before reopen");
        s.save(&id, &reopened).unwrap();
        let external = docxml::serialize(&doc("external after reopen"));
        crate::vfs::write(s.path(&id), &external).unwrap();
        assert!(s.save(&id, &doc("local edit")).is_err());
        assert_eq!(crate::vfs::read_to_string(s.path(&id)).unwrap(), external);
    }

    /// #488: every text a page had on disk that something other than the user's editing replaced.
    fn kept(s: &Store, id: &str) -> Vec<String> {
        s.versions(id)
            .iter()
            .map(|v| s.version_text(id, &v.name).unwrap())
            .collect()
    }

    fn coloured(title: &str, body: &str) -> Document {
        docxml::parse(&format!("<title>{title}</title>\n<p><span text-color=\"red\" background-color=\"yellow\">{body}</span></p>\n")).unwrap()
    }

    /// #488: a clean editor takes in what changed on disk (an older copy a sync service put
    /// back): what it showed, the text it replaces, is a version.
    #[test]
    fn an_external_revision_keeps_what_it_replaces() {
        let lib = Lib::new("external-kept");
        let mut s = lib.open();
        let id = s.create_from(&doc_with("note", "plain")).unwrap();
        let older = crate::vfs::read_to_string(s.path(&id)).unwrap();
        s.load_for_edit(&id, false).unwrap();
        s.save(&id, &coloured("note", "red words")).unwrap();
        let ours = crate::vfs::read_to_string(s.path(&id)).unwrap();
        crate::vfs::write(s.path(&id), &older).unwrap();
        assert_eq!(
            s.refresh_external(&id).unwrap().unwrap().plain_text(),
            doc_with("note", "plain").plain_text()
        );
        assert!(kept(&s, &id).contains(&ours), "{:?}", kept(&s, &id));
        // An empty file is a writer between truncating and writing, never taken in.
        crate::vfs::write(s.path(&id), "").unwrap();
        assert!(s.refresh_external(&id).is_err());
        // Another program saving as it is typed in: what it wrote is taken in, a version every five minutes.
        let n = kept(&s, &id).len();
        crate::vfs::write(s.path(&id), &ours).unwrap();
        assert!(s.refresh_external(&id).unwrap().is_some());
        assert_eq!(kept(&s, &id).len(), n);
    }

    /// #488: the interval between versions spaces this library's own saves only. Another
    /// device wrote the page a minute after the last version; opening it here and saving keeps
    /// what that device wrote, and leaving it keeps what was written here last.
    #[test]
    fn a_text_read_is_kept_whatever_the_interval() {
        let lib = Lib::new("read-kept");
        let mut s = lib.open();
        let id = s.create_from(&doc_with("note", "first")).unwrap();
        s.load_for_edit(&id, false).unwrap();
        s.save(&id, &doc_with("note", "second")).unwrap();
        // Saves in one sitting: the interval holds (one version, of the text first read).
        s.save(&id, &doc_with("note", "third")).unwrap();
        assert_eq!(kept(&s, &id).len(), 1);
        let third = crate::vfs::read_to_string(s.path(&id)).unwrap();
        s.forget_loaded(&id);
        assert_eq!(kept(&s, &id)[0], third);
        let theirs = docxml::serialize(&coloured("note", "from the other device"));
        crate::vfs::write(s.path(&id), &theirs).unwrap();
        s.load_for_edit(&id, false).unwrap();
        s.save(&id, &doc_with("note", "fourth")).unwrap();
        assert_eq!(kept(&s, &id)[0], theirs);
        // Leaving keeps what was written here last; leaving a page only read adds nothing.
        let n = kept(&s, &id).len();
        s.forget_loaded(&id);
        s.load_for_edit(&id, false).unwrap();
        s.forget_loaded(&id);
        assert_eq!(kept(&s, &id).len(), n + 1);
    }

    /// #488: writes that are not the user's editing of the page keep what they replace: a
    /// rename from the sidebar of a page that isn't open, the links of a page rewritten for a
    /// move, the undo of a rename.
    #[test]
    fn rewrites_without_an_editor_keep_what_they_replace() {
        let lib = Lib::new("rewrites-kept");
        let w = |rel: &str, text: &str| {
            let p = lib.0.join(rel);
            crate::vfs::create_dir_all(p.parent().unwrap()).unwrap();
            crate::vfs::write(p, text).unwrap();
        };
        let note = "<title>note</title>\n<p><span text-color=\"red\" background-color=\"yellow\">red words</span></p>\n";
        w("note.xml", note);
        w("P/B.xml", "<title>B</title>\n<p>b</p>\n");
        // A page mentioning one in a folder that is renamed: its link is rewritten.
        let was = "<title>Out</title>\n<p><span text-color=\"red\">red</span> <cite type=\"doc\" href=\"P/B.xml\" file-type=\"docx\">B</cite></p>\n";
        w("Out.xml", was);
        let mut s = lib.open();
        s.list();
        let by_rel = |rel: &str, s: &Store| {
            s.index
                .iter()
                .find(|(_, m)| m.rel == rel)
                .map(|(k, _)| k.clone())
                .unwrap()
        };
        let id = by_rel("note.xml", &s);
        s.rename(&id, "renamed").unwrap();
        assert_eq!(kept(&s, &id), vec![note.to_string()]);
        let out = by_rel("Out.xml", &s);
        s.rename(&by_rel("P", &s), "R").unwrap();
        assert!(
            crate::vfs::read_to_string(lib.0.join("Out.xml"))
                .unwrap()
                .contains("href=\"R/B.xml\"")
        );
        assert_eq!(kept(&s, &out), vec![was.to_string()]);
    }

    fn dev(id: &str) -> Device {
        Device {
            id: id.into(),
            ..Default::default()
        }
    }

    #[test]
    fn the_write_lock_is_local_and_shared_by_the_key() {
        let lib = Lib::new("local-lock");
        // The app opens a top-level folder by its key, the CLI and `open_at` by `library_key`: one lock still.
        let mut a =
            Store::open_as(lib.0.clone(), &uuid::Uuid::new_v4().to_string(), device()).unwrap();
        let key = library_key(&lib.0);
        a.create_from(&doc("甲")).unwrap();
        // FORMAT 5 makes no lock in the top-level folder: it would only travel to other devices.
        assert!(a.lock_path().fs_is_file() && !lib.0.join(".delu/library/.lock").fs_exists());
        // A second copy on this computer (another window, the CLI) waits for the first.
        a.begin_batch().unwrap();
        let wrote = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let other = {
            let (root, key, wrote) = (lib.0.clone(), key.clone(), wrote.clone());
            let data = crate::app_dirs::data_dir();
            std::thread::spawn(move || {
                // The same computer: the locks are in its data folder.
                crate::app_dirs::adopt_test_root(data);
                let mut b = Store::open_as(root, &key, device()).unwrap();
                b.create_from(&doc("乙")).unwrap();
                wrote.store(true, std::sync::atomic::Ordering::SeqCst);
            })
        };
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(!wrote.load(std::sync::atomic::Ordering::SeqCst));
        a.create_from(&doc("丙")).unwrap();
        a.end_batch().unwrap();
        other.join().unwrap();
        assert!(wrote.load(std::sync::atomic::Ordering::SeqCst));
        let mut titles: Vec<String> = a.list().into_iter().map(|e| e.title).collect();
        titles.sort();
        assert_eq!(titles, ["丙", "乙", "甲"]);
        // Named by the library id, and a new id (a folder copied whole) moves it.
        let was = a.lock_path();
        assert!(was.ends_with(format!("{}.lock", a.library_id())));
        a.renew_library_id().unwrap();
        assert!(
            a.lock_path() != was && a.lock_path().ends_with(format!("{}.lock", a.library_id()))
        );
        a.create_from(&doc("丁")).unwrap();
        assert!(a.lock_path().fs_is_file());
    }

    #[test]
    fn the_merged_view_is_reread_only_when_a_device_file_changed() {
        let lib = Lib::new("merged-cache");
        let mut a = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let x = a.create_from(&doc("共享")).unwrap();
        let first = meta::cached(&lib.0, "aaaa", &meta::Merged::default(), &mut vec![]);
        // Nothing changed: the same view without reading.
        assert!(
            meta::cached(&lib.0, "aaaa", &first, &mut vec![])
                .get(&x, "path")
                .is_some()
        );
        // Another device writes its file: the next write here sees it.
        meta::commit(
            &lib.0,
            &dev("bbbb"),
            &Default::default(),
            vec![(x.clone(), "pinned".into(), true.into())],
            &mut vec![],
        )
        .unwrap();
        assert_eq!(
            meta::cached(&lib.0, "aaaa", &first, &mut vec![]).get(&x, "pinned"),
            Some(&serde_json::Value::Bool(true))
        );
        a.set_width(&x, PageWidth::Wide).unwrap();
        let m = a.list().into_iter().find(|e| e.id == x).unwrap().meta;
        assert!(m.pinned && m.width == PageWidth::Wide);
        // Its own write keeps the view current, and a later one by another device still shows.
        meta::commit(
            &lib.0,
            &dev("bbbb"),
            &Default::default(),
            vec![(x.clone(), "pinned".into(), false.into())],
            &mut vec![],
        )
        .unwrap();
        a.set_width(&x, PageWidth::Standard).unwrap();
        assert!(
            !a.list()
                .into_iter()
                .find(|e| e.id == x)
                .unwrap()
                .meta
                .pinned
        );
    }

    /// The metadata shards are ordered, not flushed, one by one (`meta::put_shard`, `Flush::Ordered`):
    /// a write stopped part way must leave every shard as it was or as it was going to be.
    #[test]
    fn a_shard_write_stopped_part_way_leaves_each_shard_old_or_new() {
        let lib = Lib::new("meta-crash");
        let d = dev("cccc");
        let ids: Vec<String> = (0..300).map(|i| format!("item-{i:03}")).collect();
        let set = |on: bool| {
            ids.iter()
                .map(|i| (i.clone(), "pinned".to_string(), serde_json::Value::Bool(on)))
                .collect::<Vec<_>>()
        };
        meta::commit(&lib.0, &d, &Default::default(), set(true), &mut vec![]).unwrap();
        let shards = || -> Vec<PathBuf> {
            let mut out = vec![];
            let mut todo = vec![lib.0.clone()];
            while let Some(dir) = todo.pop() {
                for e in std::fs::read_dir(&dir).unwrap().flatten() {
                    let p = e.path();
                    if p.is_dir() {
                        todo.push(p)
                    } else if p.parent().is_some_and(|d| d.ends_with("cccc"))
                        && p.extension().is_some_and(|x| x == "json")
                        && p.file_name() != Some("device.json".as_ref())
                    {
                        out.push(p)
                    }
                }
            }
            out.sort();
            out
        };
        // Each shard's items, all with one value: the old one or the new one.
        let state = |p: &Path| -> Option<bool> {
            let v: serde_json::Value = serde_json::from_slice(&std::fs::read(p).unwrap())
                .unwrap_or_else(|e| panic!("{} torn: {e}", p.display()));
            let pins: Vec<bool> = v["items"]
                .as_object()
                .unwrap()
                .values()
                .map(|f| f["pinned"][0].as_bool().unwrap())
                .collect();
            assert!(
                pins.iter().all(|b| *b == pins[0]),
                "{} mixes old and new",
                p.display()
            );
            pins.first().copied()
        };
        let before = shards();
        assert!(
            before.len() > 63,
            "the items spread over every stop point's shards: {}",
            before.len()
        );
        for stop in [0, 1, 7, 30, 63] {
            meta::set_crash_after(Some(stop));
            let r = meta::commit(&lib.0, &d, &Default::default(), set(false), &mut vec![]);
            meta::set_crash_after(None);
            assert!(r.is_err(), "the write stopped after {stop} shards");
            let after = shards();
            assert_eq!(after, before, "no shard lost or added");
            let new = after.iter().filter(|p| state(p) == Some(false)).count();
            assert!(new <= stop, "{new} shards new after {stop} written");
            // Back to all old for the next round.
            meta::commit(&lib.0, &d, &Default::default(), set(true), &mut vec![]).unwrap();
        }
        // A crash leaves its temporary file behind: it is ignored, and the whole write then lands.
        std::fs::write(before[0].with_extension("json.0000.tmp"), b"{ torn").unwrap();
        meta::commit(&lib.0, &d, &Default::default(), set(false), &mut vec![]).unwrap();
        assert!(shards().iter().all(|p| state(p) == Some(false)));
    }

    fn loads() -> usize {
        META_LOADS.with(|n| n.get())
    }
    fn pinned(s: &mut Store, id: &str) -> bool {
        s.list()
            .into_iter()
            .find(|e| e.id == id)
            .unwrap()
            .meta
            .pinned
    }
    fn other_pins(lib: &Lib, by: &str, id: &str, on: bool) {
        meta::commit(
            &lib.0,
            &dev(by),
            &Default::default(),
            vec![(id.into(), "pinned".into(), on.into())],
            &mut vec![],
        )
        .unwrap();
    }

    #[test]
    fn nothing_is_read_again_until_a_device_file_changes() {
        let lib = Lib::new("meta-held");
        let mut a = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let x = a.create_from(&doc("共享")).unwrap();
        a.list();
        let n = loads();
        a.list();
        a.list();
        assert_eq!(loads(), n, "nothing changed: nothing read again");
        // This device's own writes keep memory and the disk together.
        a.set_width(&x, PageWidth::Wide).unwrap();
        assert!(a.list().into_iter().find(|e| e.id == x).unwrap().meta.width == PageWidth::Wide);
        assert_eq!(loads(), n, "its own write: nothing read again");
        // Another device writes: the next look reads again, and only that once.
        other_pins(&lib, "bbbb", &x, true);
        assert!(pinned(&mut a, &x));
        assert_eq!(loads(), n + 1);
        a.list();
        assert_eq!(loads(), n + 1);
    }

    /// Opening pages (`touch`) and writing what was opened when (`flush_view_state`) leave
    /// memory as the disk says: the writes after them read no device's file again.
    #[test]
    fn opening_pages_reads_nothing_again() {
        let lib = Lib::new("meta-touch");
        let mut a = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let (x, y) = (
            a.create_from(&doc("甲")).unwrap(),
            a.create_from(&doc("乙")).unwrap(),
        );
        a.list();
        let n = loads();
        for _ in 0..3 {
            a.touch(&x).unwrap();
            a.flush_view_state().unwrap();
            a.touch(&y).unwrap();
            a.set_width(&y, PageWidth::Wide).unwrap();
            a.flush_view_state().unwrap();
        }
        assert_eq!(loads(), n, "opening pages: nothing read again");
        // The times are written: a store opened afresh has them.
        let opened = a
            .list()
            .into_iter()
            .find(|e| e.id == y)
            .unwrap()
            .meta
            .opened;
        let mut b = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("aaaa")).unwrap();
        assert_eq!(
            b.list()
                .into_iter()
                .find(|e| e.id == y)
                .unwrap()
                .meta
                .opened,
            opened
        );
    }

    /// A code folder lists its notes only (docs/architecture/FORMAT.md, "What a folder shows"):
    /// not what is in dependency and build folders or ignored by git, not another
    /// program's `.xml`, not folders holding files but no notes; and none of that
    /// gets an entry written down.
    /// A folder found with pages in it (its id the one its path gives) and emptied here,
    /// by a move or a deletion, still shows, also once opened again; one holding only a picture, never shown, does not.
    #[test]
    fn a_folder_emptied_here_stays() {
        let lib = Lib::new("emptied");
        let mut s = lib.open();
        let w = |rel: &str| {
            let p = lib.0.join(rel);
            crate::vfs::create_dir_all(p.parent().unwrap()).unwrap();
            crate::vfs::write(p, "# x\n").unwrap();
        };
        w("指南/甲.md");
        w("指南/乙.md");
        w("旧/丙.md");
        crate::vfs::create_dir_all(lib.0.join("Untitled")).unwrap();
        crate::vfs::write(lib.0.join("Untitled/photo.png"), "png").unwrap();
        let list = s.list();
        let id = |rel: &str| list.iter().find(|e| e.meta.rel == rel).unwrap().id.clone();
        let (guide, old, a, b, c) = (
            id("指南"),
            id("旧"),
            id("指南/甲.md"),
            id("指南/乙.md"),
            id("旧/丙.md"),
        );
        assert_eq!(guide, meta::path_id("指南/"));
        s.move_in_tree(&a, None, None).unwrap();
        assert!(!s.index[&guide].kept, "not empty yet");
        s.move_in_tree(&b, None, None).unwrap();
        s.delete(&c, None).unwrap();
        let shown = |s: &mut Store| {
            let mut v: Vec<String> = s
                .list()
                .iter()
                .filter(|e| e.meta.folder.is_some())
                .map(|e| e.meta.rel.clone())
                .collect();
            v.sort();
            v
        };
        assert_eq!(shown(&mut s), ["指南", "旧"]);
        assert!(lib.0.join("指南").fs_is_dir() && lib.0.join("旧").fs_is_dir());
        let mut again = lib.open();
        assert_eq!(shown(&mut again), ["指南", "旧"]);
        assert!(again.index[&guide].kept && again.index[&old].kept);
    }

    #[test]
    fn a_retired_kind_in_an_index_reads_as_a_page() {
        let m: Meta = serde_json::from_str(
            r#"{"kind":"table","rel":"书单.sqlite","created":0,"modified":0}"#,
        )
        .unwrap();
        assert_eq!(m.kind, DocKind::Doc);
    }

    #[test]
    fn an_old_refs_hidden_in_saved_meta_is_ignored() {
        // Slice 12: the field is gone; a library saved by an older build still
        // loads, and the next write no longer carries it.
        let m: Meta =
            serde_json::from_str(r#"{"refs_hidden":true,"reading":true,"created":0,"modified":0}"#)
                .unwrap();
        assert!(m.reading);
        assert!(
            !serde_json::to_string(&m).unwrap().contains("refs_hidden"),
            "the retired field is not written again"
        );
        let a: Attached =
            serde_json::from_str(r#"{"id":"x","created":0,"modified":0,"refs_hidden":true}"#)
                .unwrap();
        assert!(
            !serde_json::to_string(&a).unwrap().contains("refs_hidden"),
            "the retired field leaves the index too"
        );
    }

    #[test]
    fn a_code_folder_lists_its_notes_only() {
        let lib = Lib::new("code-folder");
        let mut s = lib.open();
        let w = |rel: &str, text: &str| {
            let p = lib.0.join(rel);
            crate::vfs::create_dir_all(p.parent().unwrap()).unwrap();
            crate::vfs::write(p, text).unwrap();
        };
        w("app/package.json", "{}");
        w("app/README.md", "# App\n");
        w("app/node_modules/left-pad/README.md", "# left-pad\n");
        w("app/build/out.md", "generated\n");
        w("app/src/deep/main.rs", "fn main() {}\n");
        w("app/docs/guide.md", "# Guide\n");
        w("app/docs/draft.md", "# Draft\n");
        w("app/.gitignore", "docs/draft.md\nscratch/\n");
        w("app/scratch/todo.md", "x\n");
        w(
            "app/pom.xml",
            "<?xml version=\"1.0\"?>\n<project><modelVersion>4.0.0</modelVersion></project>\n",
        );
        w("app/res/layout/main.xml", "<LinearLayout/>\n");
        w("app/notes.xml", "<title>Notes</title>\n<p>ours</p>\n");
        w("app/.git/info/exclude", "private.md\n");
        w("app/private.md", "x\n");
        // A folder called build with no project file beside it is a folder of notes.
        w("journal/build/day.md", "# Day\n");
        w("journal/target/goal.md", "# Goal\n");
        // Nothing at all in it: shown, as the Finder shows it (#493).
        crate::vfs::create_dir_all(lib.0.join("empty/inner")).unwrap();
        let mine = s.create_folder("我的空文件夹", None).unwrap();
        let list = s.list();
        let mut rels: Vec<String> = list
            .iter()
            .map(|e| {
                if e.meta.folder.is_some() {
                    format!("{}/", e.meta.rel)
                } else {
                    e.meta.rel.clone()
                }
            })
            .collect();
        rels.sort();
        assert_eq!(
            rels,
            [
                "app/",
                "app/README.md",
                "app/docs/",
                "app/docs/guide.md",
                "app/notes.xml",
                "empty/",
                "empty/inner/",
                "journal/",
                "journal/build/",
                "journal/build/day.md",
                "journal/target/",
                "journal/target/goal.md",
                "我的空文件夹/"
            ]
        );
        assert!(
            list.iter().any(|e| e.id == mine),
            "made here: shown though empty"
        );
        let disk = lib.index();
        assert!(
            disk.keys().all(|k| rels.contains(k)),
            "nothing else written down: {:?}",
            disk.keys()
                .filter(|k| !rels.contains(k))
                .collect::<Vec<_>>()
        );
        // Looked inside once; a file rewritten is looked at again.
        w("app/res/layout/main.xml", "<title>Layout notes</title>\n");
        assert!(
            s.list()
                .iter()
                .any(|e| e.meta.rel == "app/res/layout/main.xml")
        );
    }

    /// #493: what the Finder does in the library shows in the app at the next look (the 2 s
    /// `FolderShape` poll, then `list`): a folder made there, empty; one copied in with notes; a
    /// note copied into it, renamed, deleted. A folder holding only files that are not notes
    /// stays out, as in a code checkout.
    #[test]
    fn what_the_finder_does_shows_at_the_next_look() {
        let lib = Lib::new("finder");
        let mut s = lib.open();
        let rels = |s: &mut Store| {
            let mut r: Vec<String> = s
                .list()
                .iter()
                .map(|e| {
                    if e.meta.folder.is_some() {
                        format!("{}/", e.meta.rel)
                    } else {
                        e.meta.rel.clone()
                    }
                })
                .collect();
            r.sort();
            r
        };
        let before = rels(&mut s);
        let mut poll = FolderShape::default();
        let mut shape = poll.poll(&lib.0);
        // The poll that reuses what it read (`FolderShape`) sees it too.
        let mut changed = |want: bool| {
            let now = poll.poll(&lib.0);
            assert_eq!(now, Store::shape_at(&lib.0));
            assert_eq!(now != shape, want);
            shape = now;
        };
        crate::vfs::create_dir_all(lib.0.join("未命名文件夹")).unwrap();
        crate::vfs::write(lib.0.join("未命名文件夹/.DS_Store"), "x").unwrap();
        changed(true);
        assert_eq!(
            rels(&mut s),
            [before.clone(), vec!["未命名文件夹/".into()]].concat()
        );
        crate::vfs::create_dir_all(lib.0.join("拷进来/子")).unwrap();
        crate::vfs::write(lib.0.join("拷进来/a.md"), "# A\n").unwrap();
        crate::vfs::write(lib.0.join("拷进来/子/b.md"), "# B\n").unwrap();
        changed(true);
        assert!(rels(&mut s).ends_with(&[
            "拷进来/".into(),
            "拷进来/a.md".into(),
            "拷进来/子/".into(),
            "拷进来/子/b.md".into(),
            "未命名文件夹/".into()
        ]));
        crate::vfs::write(lib.0.join("未命名文件夹/c.md"), "# C\n").unwrap();
        changed(true);
        assert!(rels(&mut s).contains(&"未命名文件夹/c.md".into()));
        crate::vfs::rename(lib.0.join("拷进来/a.md"), lib.0.join("拷进来/a2.md")).unwrap();
        changed(true);
        let now = rels(&mut s);
        assert!(now.contains(&"拷进来/a2.md".into()) && !now.contains(&"拷进来/a.md".into()));
        crate::vfs::remove_file(lib.0.join("拷进来/子/b.md")).unwrap();
        changed(true);
        // Emptied outside: still a folder, as the Finder shows it.
        assert!(rels(&mut s).ends_with(&[
            "拷进来/".into(),
            "拷进来/a2.md".into(),
            "拷进来/子/".into(),
            "未命名文件夹/".into(),
            "未命名文件夹/c.md".into()
        ]));
        crate::vfs::write(lib.0.join("拷进来/子/photo.png"), "png").unwrap();
        changed(true);
        assert!(
            !rels(&mut s).contains(&"拷进来/子/".into()),
            "only files that are not notes: left out"
        );
        crate::vfs::write(lib.0.join("拷进来/a2.md"), "# A saved\n").unwrap();
        changed(false);
    }

    /// An entry an older build wrote down that the rules now hide (a folder that
    /// became build output, a file git now ignores) stays on disk as it was and is
    /// only not listed: nothing is read again for it, and it comes back with its id.
    #[test]
    fn what_is_hidden_now_keeps_its_entry() {
        let lib = Lib::new("hidden-kept");
        let mut s = lib.open();
        let w = |rel: &str, text: &str| {
            let p = lib.0.join(rel);
            crate::vfs::create_dir_all(p.parent().unwrap()).unwrap();
            crate::vfs::write(p, text).unwrap();
        };
        w("proj/README.md", "# Proj\n");
        w("proj/build/notes.md", "# Notes\n");
        let id = |s: &mut Store| {
            s.list()
                .into_iter()
                .find(|e| e.meta.rel == "proj/build/notes.md")
                .map(|e| e.id)
        };
        let was = id(&mut s).expect("a folder called build of notes");
        s.set_pinned(&was, true).unwrap();
        w("proj/package.json", "{}");
        assert_eq!(id(&mut s), None, "beside package.json, build is output");
        let n = loads();
        s.list();
        s.list();
        assert_eq!(loads(), n, "hidden, not gone: nothing read again");
        assert!(lib.index().contains_key("proj/build/notes.md"));
        crate::vfs::remove_file(lib.0.join("proj/package.json")).unwrap();
        assert_eq!(id(&mut s).as_deref(), Some(was.as_str()));
        assert!(
            s.list().into_iter().any(|e| e.id == was && e.meta.pinned),
            "its settings kept"
        );
    }

    #[test]
    fn a_file_not_here_yet_keeps_nothing_read_again_until_it_arrives() {
        // Another device's entry for a file still on its way (or gone there).
        let lib = Lib::new("meta-absent");
        let mut a = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let x = a.create_from(&doc("甲")).unwrap();
        meta::commit(
            &lib.0,
            &dev("bbbb"),
            &Default::default(),
            vec![
                ("far".into(), "path".into(), "远方.md".into()),
                ("far".into(), "pinned".into(), true.into()),
            ],
            &mut vec![],
        )
        .unwrap();
        assert!(
            a.list().iter().all(|e| e.id != "far"),
            "not here: not listed"
        );
        let n = loads();
        a.list();
        a.list();
        assert_eq!(loads(), n, "only its file is missing: nothing read again");
        // This device's writes keep it out of memory and leave its entry on disk.
        a.set_width(&x, PageWidth::Wide).unwrap();
        a.list();
        assert_eq!(loads(), n);
        assert_eq!(
            meta::load(&lib.0, "aaaa", &mut vec![]).get("far", "pinned"),
            Some(&serde_json::Value::Bool(true))
        );
        // The file arrives: read again once, and it keeps what its device set.
        crate::vfs::write(lib.0.join("远方.md"), "# 远方\n").unwrap();
        let far = a
            .list()
            .into_iter()
            .find(|e| e.id == "far")
            .expect("arrived: listed by its device's id");
        assert!(far.meta.pinned);
        assert_eq!(loads(), n + 1);
        a.list();
        assert_eq!(loads(), n + 1);
    }

    #[test]
    fn another_devices_write_reaches_list_and_saving() {
        let lib = Lib::new("meta-other");
        let mut a = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let x = a.create_from(&doc("甲")).unwrap();
        a.list();
        other_pins(&lib, "bbbb", &x, true);
        assert!(pinned(&mut a, &x), "list sees it");
        // Written there while this device saves without listing first: the save
        // takes it in and does not put the old value back.
        other_pins(&lib, "bbbb", &x, false);
        a.set_width(&x, PageWidth::Wide).unwrap();
        let merged = meta::load(&lib.0, "aaaa", &mut vec![]);
        assert_eq!(
            merged.get(&x, "pinned"),
            Some(&serde_json::Value::Bool(false))
        );
        assert!(merged.get(&x, "width").is_some());
        let m = a.list().into_iter().find(|e| e.id == x).unwrap().meta;
        assert!(!m.pinned && m.width == PageWidth::Wide);
        // And a change by this device afterwards still goes on top of it.
        a.set_pinned(&x, true).unwrap();
        assert_eq!(
            meta::load(&lib.0, "aaaa", &mut vec![]).get(&x, "pinned"),
            Some(&serde_json::Value::Bool(true))
        );
    }

    #[test]
    fn a_device_file_removed_or_added_is_noticed() {
        let lib = Lib::new("meta-files");
        let mut a = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let x = a.create_from(&doc("甲")).unwrap();
        a.list();
        other_pins(&lib, "bbbb", &x, true);
        assert!(pinned(&mut a, &x));
        crate::vfs::remove_dir_all(meta::dir(&lib.0).join("bbbb")).unwrap();
        assert!(!pinned(&mut a, &x), "its file gone, so is what it said");
        other_pins(&lib, "cccc", &x, true);
        assert!(pinned(&mut a, &x), "a new device's file");
    }

    #[test]
    fn a_rewrite_with_the_same_size_and_time_is_noticed() {
        // A sync (iCloud, a git checkout, rsync -t) may put a file back with the
        // time it had where it was written, and a change may keep its size; a
        // write in the same tick of a coarse clock (Linux's) keeps the change
        // time too: the file was seen within that tick, so its contents decide.
        let lib = Lib::new("meta-same-time");
        let mut a = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let x = a.create_from(&doc("甲")).unwrap();
        other_pins(&lib, "bbbb", &x, true);
        assert!(pinned(&mut a, &x));
        meta::seen_as_changed(&lib.0, a.merged.get_mut());
        let path = lib.dev_file("bbbb", &x);
        let was = crate::vfs::metadata(&path).unwrap();
        let text = crate::vfs::read_to_string(&path).unwrap();
        assert_eq!(text.matches("true").count(), 1);
        crate::vfs::write(&path, text.replace("true", "null")).unwrap();
        crate::vfs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(was.modified().unwrap())
            .unwrap();
        let now = crate::vfs::metadata(&path).unwrap();
        assert_eq!(
            (now.len(), now.modified().unwrap()),
            (was.len(), was.modified().unwrap())
        );
        meta::change_times_held(&lib.0, a.merged.get_mut());
        assert!(!pinned(&mut a, &x));
        // Read again, and the same holds for the next write.
        meta::seen_as_changed(&lib.0, a.merged.get_mut());
        crate::vfs::write(
            &path,
            crate::vfs::read_to_string(&path)
                .unwrap()
                .replace("null", "true"),
        )
        .unwrap();
        meta::change_times_held(&lib.0, a.merged.get_mut());
        assert!(pinned(&mut a, &x));
    }

    #[test]
    fn a_file_is_trusted_on_its_stat_only_a_tick_after_it_changed() {
        let t = web_time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_800_000_000);
        let s = |len, changed| meta::Stat {
            len,
            modified: Some(t),
            written: 7,
            changed: Some(changed),
            dataless: false,
        };
        let sec = std::time::Duration::from_secs(1);
        // Changed within the tick before it was seen, or ahead of this clock.
        assert!(
            meta::racy(&s(1, t), t)
                && meta::racy(&s(1, t), t + sec)
                && meta::racy(&s(1, t + sec), t)
        );
        assert!(
            !meta::racy(&s(1, t), t + 2 * sec)
                && !meta::racy(
                    &meta::Stat {
                        changed: None,
                        ..s(1, t)
                    },
                    t
                )
        );
        assert!(!meta::racy(
            &meta::Stat {
                dataless: true,
                ..s(1, t)
            },
            t
        ));
        // Seen a tick after: the same stat is enough, the contents aren't read.
        let settled = meta::Seen {
            stat: s(1, t),
            contents: None,
        };
        assert!(meta::unchanged(&settled, &s(1, t), || unreachable!()));
        assert!(!meta::unchanged(&settled, &s(2, t), || unreachable!()));
        // Seen within it: the same stat, and then the same contents.
        let racy = meta::Seen {
            stat: s(1, t),
            contents: Some(42),
        };
        assert!(meta::unchanged(&racy, &s(1, t), || 42));
        assert!(!meta::unchanged(&racy, &s(1, t), || 43));
        assert!(!meta::unchanged(&racy, &s(1, t + sec), || unreachable!()));
        // Seen for real: the contents are hashed only within the tick.
        let lib = Lib::new("meta-racy");
        crate::vfs::create_dir_all(&lib.0).unwrap();
        let p = lib.0.join("f.json");
        crate::vfs::write(&p, "{}").unwrap();
        let st = meta::stat(&p, Some(&crate::vfs::metadata(&p).unwrap()));
        let Some(changed) = st.changed else { return };
        assert!(meta::seen(&p, st.clone(), changed).contents.is_some());
        assert!(meta::seen(&p, st, changed + 2 * sec).contents.is_none());
    }

    #[test]
    fn devices_are_named_or_labelled() {
        let d = Device {
            id: "9b2f0c1e".into(),
            name: String::new(),
            platform: "macos".into(),
        };
        assert_eq!(d.label(), "macOS 9b2f");
        assert_eq!(
            Device {
                name: " Sida 的 MacBook ".into(),
                ..d.clone()
            }
            .label(),
            "Sida 的 MacBook"
        );
        assert_eq!(
            Device {
                platform: String::new(),
                ..d
            }
            .label(),
            "? 9b2f"
        );
        set_device_name("书房的 Mac");
        assert_eq!(device().name, "书房的 Mac");
        set_device_name("");
    }

    #[test]
    fn retiring_a_device_keeps_the_merged_view() {
        let lib = Lib::new("retire");
        let mut a = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let x = a.create_from(&doc("甲")).unwrap();
        let y = a.create_from(&doc("乙")).unwrap();
        let file = |d: &str| meta::dir(&lib.0).join(format!("{d}.json"));
        // "eeee": wins x's pinned and y's width, loses x's width to a later write here,
        // and ties "dddd" on y's width (it wins that tie by its id).
        let t = crate::time::now_ms();
        crate::vfs::write(file("eeee"), serde_json::to_vec(&serde_json::json!({ "v": 1, "device": { "id": "eeee", "name": "旧电脑", "platform": "windows" },
            "items": { (x.clone()): { "pinned": [true, t], "width": ["full", 1] }, (y.clone()): { "width": ["wide", t] } } })).unwrap()).unwrap();
        crate::vfs::write(
            file("dddd"),
            serde_json::to_vec(&serde_json::json!({ "v": 1, "device": { "id": "dddd" },
            "items": { (y.clone()): { "width": ["full", t] } } }))
            .unwrap(),
        )
        .unwrap();
        a.set_width(&x, PageWidth::Wide).unwrap();
        let view = || {
            let m = meta::load(&lib.0, "aaaa", &mut vec![]);
            m.items
                .into_iter()
                .map(|(i, f)| {
                    (
                        i,
                        f.into_iter()
                            .map(|(k, w)| (k, w.v))
                            .collect::<BTreeMap<_, _>>(),
                    )
                })
                .collect::<BTreeMap<_, _>>()
        };
        let before = view();
        assert_eq!(before[&y]["width"], "wide");
        let listed: Vec<String> = a.devices().into_iter().map(|d| d.device.id).collect();
        assert!(listed.contains(&"eeee".to_string()) && listed.contains(&"aaaa".to_string()));
        assert_eq!(
            a.devices()
                .into_iter()
                .find(|d| d.device.id == "eeee")
                .unwrap()
                .last,
            t
        );
        assert!(a.retire_device("aaaa").is_err() && a.retire_device("ffff").is_err());
        a.retire_device("eeee").unwrap();
        assert_eq!(view(), before);
        assert!(!file("eeee").fs_exists() && file("dddd").fs_exists());
        assert!(!a.devices().iter().any(|d| d.device.id == "eeee"));
        let m = a.list().into_iter().find(|e| e.id == x).unwrap().meta;
        assert!(m.pinned && m.width == PageWidth::Wide);
    }

    #[test]
    fn attachments_come_in_under_new_names() {
        let lib = Lib::new("attach");
        let s = lib.open();
        let src = lib.0.with_extension("src");
        crate::vfs::create_dir_all(&src).unwrap();
        crate::vfs::write(src.join("截图.PNG"), b"png").unwrap();
        let one = s.import_attachment(&src.join("截图.PNG")).unwrap();
        let two = s.import_attachment(&src.join("截图.PNG")).unwrap();
        assert!(
            one.starts_with(".assets/") && one.ends_with(".PNG") && one != two,
            "{one} {two}"
        );
        assert_eq!(crate::vfs::read(lib.0.join(&one)).unwrap(), b"png");
        assert!(s.import_attachment(&src.join("没有.png")).is_err());
    }

    #[test]
    fn format_4_moves_to_device_files() {
        let lib = Lib::new("v4to5");
        STAY_4.with(|k| k.set(true));
        let mut s = lib.open();
        let a = s.create_from(&doc("甲")).unwrap();
        let f = s.create_folder("夹", None).unwrap();
        let b = s.create_from_in(&doc("乙"), Some(&f)).unwrap();
        s.set_pinned(&a, true).unwrap();
        s.set_width(&b, PageWidth::Wide).unwrap();
        let mut st = s.settings();
        st.set_history_limit(7);
        st.scroll_top.insert(a.clone(), [3., 12.5]);
        s.save_settings(&st).unwrap();
        Store::save_look_at(
            &lib.0,
            &FolderLook {
                theme: Some("墨".into()),
                ..Default::default()
            },
        )
        .unwrap();
        drop(s);
        assert_eq!(Store::format_at(&lib.0), 4);
        STAY_4.with(|k| k.set(false));
        let mut s = lib.open();
        // 4 → 5 → 6 in one go.
        assert!(s.v6 && Store::format_at(&lib.0) == 6, "{:?}", s.warnings);
        assert!(
            meta::dir(&lib.0).join(device().id).fs_is_dir()
                && lib.0.join(".delu/library/index.json.v4").fs_is_file()
                && !lib.0.join(".delu/library/index.json").fs_exists()
        );
        let list = s.list();
        let by = |id: &str| list.iter().find(|e| e.id == id).unwrap().meta.clone();
        assert!(
            by(&a).pinned
                && by(&b).width == PageWidth::Wide
                && by(&b).parent.as_deref() == Some(f.as_str())
        );
        assert_eq!(s.settings().history_limit(), 7);
        assert_eq!(s.scroll_top(&a), Some((3, 12.5)));
        assert_eq!(Store::look_at(&lib.0).theme.as_deref(), Some("墨"));
        // Opened by a build that only knows 4, it is refused; one still open stops writing.
        STAY_4.with(|k| k.set(true));
        let lib4 = Lib::new("v4open");
        let mut old = lib4.open();
        STAY_4.with(|k| k.set(false));
        let x = old.create_from(&doc("丙")).unwrap();
        let mut new = lib4.open();
        assert!(new.v6 && new.list().iter().any(|e| e.id == x));
        assert!(
            old.set_pinned(&x, true)
                .unwrap_err()
                .to_string()
                .contains("new format")
        );
    }

    /// Pages in folder `parent`, in the order the sidebar shows them.
    fn in_order(s: &mut Store, parent: Option<&str>) -> Vec<String> {
        let mut v: Vec<(bool, u64, std::cmp::Reverse<u64>, String)> = s
            .list()
            .into_iter()
            .filter(|e| e.meta.parent.as_deref() == parent && !e.meta.local())
            .map(|e| {
                let p = e.meta.place();
                (!p.0, p.1, p.2, e.id)
            })
            .collect();
        v.sort();
        v.into_iter().map(|x| x.3).collect()
    }

    #[test]
    fn format_5_moves_to_6() {
        let lib = Lib::new("v5to6");
        STAY_5.with(|k| k.set(true));
        let mut s = lib.open();
        STAY_5.with(|k| k.set(false));
        assert!(s.v5 && !s.v6);
        let f = s.create_folder("夹", None).unwrap();
        let kids: Vec<String> = ["一", "二", "三", "四"]
            .iter()
            .map(|t| s.create_from_in(&doc(t), Some(&f)).unwrap())
            .collect();
        s.move_in_tree(&kids[3], Some(&f), Some(&kids[0])).unwrap();
        s.set_pinned(&kids[1], true).unwrap();
        let gone = kids[2].clone();
        s.delete(&gone, None).unwrap();
        let order = in_order(&mut s, Some(&f));
        drop(s);
        let state = |lib: &Lib| {
            let mut s = lib.open();
            assert!(s.v6 && Store::format_at(&lib.0) == 6, "{:?}", s.warnings);
            let trash: Vec<(String, Option<String>)> = s
                .list_trash()
                .into_iter()
                .map(|t| (t.id, t.parent))
                .collect();
            (
                in_order(&mut s, Some(&f)),
                trash,
                s.list()
                    .into_iter()
                    .find(|e| e.id == kids[1])
                    .unwrap()
                    .meta
                    .pinned,
            )
        };
        let first = state(&lib);
        assert_eq!(
            first,
            (order.clone(), vec![(gone.clone(), Some(f.clone()))], true)
        );
        let trash = lib.0.join(".delu/library/trash");
        assert!(trash.join("index.json.v5").fs_is_file() && !trash.join("index.json").fs_exists());
        let file = lib.meta_text();
        assert!(
            file.contains("\"trashed\"") && file.contains("\"order\": [\n"),
            "{file}"
        );
        // A crash after this device's file, before the marker: done again, the same.
        let marker = lib.0.join(".delu/library/format.json");
        let m: FormatMarker = reread(&marker).unwrap();
        write_atomic(
            &marker,
            &serde_json::to_vec(&FormatMarker {
                format: 5,
                id: m.id,
            })
            .unwrap(),
        )
        .unwrap();
        crate::vfs::rename(trash.join("index.json.v5"), trash.join("index.json")).unwrap();
        let mine = lib.meta_text();
        assert_eq!(state(&lib), first);
        let keys = |t: &str| -> Vec<String> {
            let v: serde_json::Value = serde_json::from_str(t).unwrap();
            kids.iter()
                .filter_map(|k| v["items"][k]["order"][0].as_str().map(str::to_string))
                .collect()
        };
        assert_eq!(keys(&lib.meta_text()), keys(&mine));
        // Restored, it goes back where it was.
        let mut s = lib.open();
        s.restore(&gone).unwrap();
        assert_eq!(
            s.list()
                .into_iter()
                .find(|e| e.id == gone)
                .unwrap()
                .meta
                .parent
                .as_deref(),
            Some(f.as_str())
        );
        assert!(s.list_trash().is_empty());
        // A FORMAT 5 build still open stops writing once it is 6.
        STAY_5.with(|k| k.set(true));
        let lib5 = Lib::new("v5open");
        let mut old = lib5.open();
        STAY_5.with(|k| k.set(false));
        let x = old.create_from(&doc("丙")).unwrap();
        let mut new = lib5.open();
        assert!(new.v6 && new.list().iter().any(|e| e.id == x));
        assert!(
            old.set_pinned(&x, true)
                .unwrap_err()
                .to_string()
                .contains("new format")
        );
        // … and one opening it refuses it (`format > FORMAT`, as 5 would see it).
        let marker = lib5.0.join(".delu/library/format.json");
        let m: FormatMarker = reread(&marker).unwrap();
        write_atomic(
            &marker,
            &serde_json::to_vec(&FormatMarker {
                format: FORMAT + 1,
                id: m.id,
            })
            .unwrap(),
        )
        .unwrap();
        assert!(Store::open_as(lib5.0.clone(), &library_key(&lib5.0), device()).is_err());
    }

    #[test]
    fn devices_share_the_trash() {
        let lib = Lib::new("trash-devices");
        let mut a = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let [x, y, z] = ["甲", "乙", "丙"].map(|t| a.create_from(&doc(t)).unwrap());
        let mut b = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("bbbb")).unwrap();
        b.list();
        // Each deletes one: both are in the 回收站 on both.
        a.delete(&x, None).unwrap();
        b.delete(&y, None).unwrap();
        let ids = |s: &mut Store| {
            let mut v: Vec<String> = s.list_trash().into_iter().map(|t| t.id).collect();
            v.sort();
            v
        };
        let both = {
            let mut v = vec![x.clone(), y.clone()];
            v.sort();
            v
        };
        assert_eq!(ids(&mut a), both);
        assert_eq!(ids(&mut b), both);
        // Deleted on one, restored on the other: the later write holds.
        a.delete(&z, None).unwrap();
        assert!(ids(&mut b).contains(&z));
        b.restore(&z).unwrap();
        assert!(!ids(&mut a).contains(&z) && a.list().iter().any(|e| e.id == z));
        // A record before its file: not shown until the file is here.
        let file = a.trash_path(&x);
        let away = lib.0.join("away.xml");
        crate::vfs::rename(&file, &away).unwrap();
        assert!(!ids(&mut b).contains(&x));
        crate::vfs::rename(&away, &file).unwrap();
        assert!(ids(&mut b).contains(&x));
        // 彻底删除: gone on both, a tombstone in the device's file.
        b.purge(&x).unwrap();
        assert!(!ids(&mut a).contains(&x));
        assert!(lib.dev_text("bbbb").contains("\"purged\""));
    }

    /// Device `d`'s shards made back into one whole file, as the
    /// development builds of FORMAT 6 wrote it.
    fn unshard(lib: &Lib, d: &str) {
        let own = meta::dir(&lib.0).join(d);
        let device: serde_json::Value = reread(&own.join("device.json")).unwrap();
        let v = serde_json::json!({ "v": 1, "device": device, "items": lib.dev_items(d)["items"] });
        crate::vfs::remove_dir_all(&own).unwrap();
        crate::vfs::write(
            meta::dir(&lib.0).join(format!("{d}.json")),
            serde_json::to_vec_pretty(&v).unwrap(),
        )
        .unwrap();
    }

    /// Every field of the merged view: value, stamp and device.
    fn view(lib: &Lib) -> BTreeMap<String, BTreeMap<String, (serde_json::Value, u64, String)>> {
        meta::load(&lib.0, "", &mut vec![])
            .items
            .into_iter()
            .map(|(id, f)| {
                (
                    id,
                    f.into_iter()
                        .map(|(k, w)| (k, (w.v, w.ts, w.dev)))
                        .collect(),
                )
            })
            .collect()
    }

    /// A folder's files by name, with what they hold.
    fn contents(dir: &Path) -> BTreeMap<String, Vec<u8>> {
        crate::vfs::read_dir(dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".json"))
            .map(|e| {
                (
                    e.file_name().to_string_lossy().into_owned(),
                    crate::vfs::read(e.path()).unwrap(),
                )
            })
            .collect()
    }

    /// A folder's files by name, with what changes whenever one is written.
    fn written_stamps(dir: &Path) -> BTreeMap<String, u64> {
        crate::vfs::read_dir(dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".json"))
            .map(|e| {
                let m = crate::vfs::metadata(e.path()).unwrap();
                (
                    e.file_name().to_string_lossy().into_owned(),
                    meta::written(&e.path(), Some(&m), false),
                )
            })
            .collect()
    }

    /// Two devices' whole files (development FORMAT 6): 回收站, 彻底删除,
    /// 置顶, 星标 and hand order. Returns the folder and its pages.
    fn whole_file_library(lib: &Lib) -> (String, Vec<String>) {
        let mut a = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let f = a.create_folder("夹", None).unwrap();
        let p: Vec<String> = (0..8)
            .map(|n| a.create_from_in(&doc(&format!("页{n}")), Some(&f)).unwrap())
            .collect();
        a.move_in_tree(&p[0], Some(&f), None).unwrap();
        a.set_pinned(&p[1], true).unwrap();
        let mut b = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("bbbb")).unwrap();
        b.list();
        b.set_width(&p[2], PageWidth::Wide).unwrap();
        b.move_in_tree(&p[5], Some(&f), Some(&p[1])).unwrap();
        b.set_pinned(&p[1], false).unwrap();
        a.delete(&p[3], None).unwrap();
        a.delete(&p[4], None).unwrap();
        a.purge(&p[4]).unwrap();
        drop((a, b));
        unshard(lib, "aaaa");
        unshard(lib, "bbbb");
        (f, p)
    }

    #[test]
    fn whole_device_files_become_shards() {
        let lib = Lib::new("to-shards");
        let (f, p) = whole_file_library(&lib);
        let before = view(&lib);
        assert!(
            before[&p[4]].contains_key("purged")
                && before[&p[3]].contains_key("trashed")
                && before[&p[2]].contains_key("width")
        );
        // What a third device lists, before and after.
        let listed = |lib: &Lib| {
            let mut c = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("cccc")).unwrap();
            let mut l: Vec<(String, Meta)> = c.list().into_iter().map(|e| (e.id, e.meta)).collect();
            l.sort_by(|a, b| a.0.cmp(&b.0));
            let mut t: Vec<String> = c.list_trash().into_iter().map(|t| t.id).collect();
            t.sort();
            (l, t, in_order(&mut c, Some(&f)))
        };
        let list = listed(&lib);
        assert_eq!(list.1, vec![p[3].clone()]);
        let whole = crate::vfs::read(meta::dir(&lib.0).join("aaaa.json")).unwrap();
        crate::vfs::write(meta::dir(&lib.0).join("aaaa.json.bak"), &whole).unwrap();
        // This device converts its own file only, its backup with it (`.single` is one).
        let mut a = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("aaaa")).unwrap();
        assert!(a.warnings.is_empty(), "{:?}", a.warnings);
        let d = meta::dir(&lib.0);
        assert!(
            d.join("aaaa").fs_is_dir()
                && !d.join("aaaa.json").fs_exists()
                && !d.join("aaaa.tmp").fs_exists()
        );
        assert!(!d.join("aaaa.json.bak").fs_exists());
        assert_eq!(crate::vfs::read(d.join("aaaa.json.single")).unwrap(), whole);
        assert!(
            d.join("bbbb.json").fs_is_file() && !d.join("bbbb").fs_exists(),
            "the other device's stays whole"
        );
        assert_eq!(view(&lib), before);
        assert!(a.list().iter().any(|e| e.id == p[0]));
        assert_eq!(listed(&lib), list);
        // The other device, when it opens.
        drop(a);
        Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("bbbb")).unwrap();
        assert!(
            d.join("bbbb").fs_is_dir()
                && !d.join("bbbb.json").fs_exists()
                && d.join("bbbb.json.single").fs_is_file()
        );
        assert_eq!(view(&lib), before);
        assert_eq!(listed(&lib), list);
        // Opened again: nothing to convert, nothing written.
        let stamps = written_stamps(&d.join("aaaa"));
        let a = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("aaaa")).unwrap();
        assert!(!meta::needs_shards(&lib.0, "aaaa") && a.warnings.is_empty());
        assert_eq!(written_stamps(&d.join("aaaa")), stamps);
        drop(a);
        // The `.single` copy stays 30 days, then the day's clean-up removes it.
        let t = meta::now_ms();
        let open_at = |days: u64| {
            meta::CLOCK.with(|c| c.set(Some(t + days * meta::DAY_MS)));
            let mut a = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("aaaa")).unwrap();
            a.list();
            assert!(
                d.join("aaaa.json.single").fs_is_file(),
                "not on the way to the first list"
            );
            a.list();
            meta::CLOCK.with(|c| c.set(None));
        };
        open_at(29);
        assert!(d.join("aaaa.json.single").fs_is_file());
        open_at(31);
        assert!(!d.join("aaaa.json.single").fs_exists() && d.join("bbbb.json.single").fs_is_file());
        assert_eq!(view(&lib), before);
    }

    /// A crash midway through `to_shards`: opened again, the same result.
    #[test]
    fn a_conversion_cut_short_ends_the_same() {
        let lib = Lib::new("to-shards-crash");
        whole_file_library(&lib);
        let d = meta::dir(&lib.0);
        let whole = crate::vfs::read(d.join("aaaa.json")).unwrap();
        meta::to_shards(&lib.0, &dev("aaaa"), &mut vec![]).unwrap();
        let (shards, before) = (contents(&d.join("aaaa")), view(&lib));
        // Cut short while writing `<id>.tmp/`.
        crate::vfs::remove_dir_all(d.join("aaaa")).unwrap();
        crate::vfs::write(d.join("aaaa.json"), &whole).unwrap();
        crate::vfs::create_dir_all(d.join("aaaa.tmp")).unwrap();
        crate::vfs::write(d.join("aaaa.tmp/07.json"), b"{ half").unwrap();
        assert!(!view(&lib).is_empty(), "the folder half made is not read");
        let a = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("aaaa")).unwrap();
        assert!(a.warnings.is_empty(), "{:?}", a.warnings);
        assert!(!d.join("aaaa.tmp").fs_exists() && !d.join("aaaa.json").fs_exists());
        assert_eq!(
            (contents(&d.join("aaaa")), view(&lib)),
            (shards.clone(), before.clone())
        );
        drop(a);
        // Cut short before the whole file went: only that is left to do.
        crate::vfs::write(d.join("aaaa.json"), &whole).unwrap();
        assert_eq!(view(&lib), before, "the folder counts, not the file");
        let stamps = written_stamps(&d.join("aaaa"));
        let a = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("aaaa")).unwrap();
        assert!(a.warnings.is_empty(), "{:?}", a.warnings);
        assert!(!d.join("aaaa.json").fs_exists());
        assert_eq!(
            written_stamps(&d.join("aaaa")),
            stamps,
            "the shards are not written again"
        );
        assert_eq!((contents(&d.join("aaaa")), view(&lib)), (shards, before));
    }

    #[test]
    fn a_change_rewrites_its_shard_only() {
        let lib = Lib::new("shard-write");
        let mut a = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let ids: Vec<String> = (0..40)
            .map(|n| a.create_from(&doc(&format!("页{n}"))))
            .collect::<Result<_>>()
            .unwrap();
        a.list();
        let own = meta::dir(&lib.0).join("aaaa");
        let before = written_stamps(&own);
        assert!(before.len() > 20, "{before:?}");
        a.set_pinned(&ids[7], true).unwrap();
        let after = written_stamps(&own);
        let changed: Vec<&String> = before
            .keys()
            .filter(|k| before.get(*k) != after.get(*k))
            .collect();
        assert_eq!(
            changed,
            vec![&format!("{:02x}.json", meta::shard_of(&ids[7]))]
        );
    }

    fn gone_of(lib: &Lib, d: &str, id: &str) -> bool {
        lib.dev_items(d)["items"][id]["gone"].is_array()
    }

    /// Deleted outside the app (sync.md 3.3): a tombstone, written only by a
    /// device that saw the file and finds it gone in a whole scan.
    #[test]
    fn a_file_deleted_outside_gets_a_tombstone() {
        let lib = Lib::new("gone");
        let mut a = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let x = a.create_from(&doc("甲")).unwrap();
        a.list();
        a.list();
        let mut b = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("bbbb")).unwrap();
        assert!(b.list().iter().any(|e| e.id == x));
        let file = a.path(&x);
        let text = crate::vfs::read(&file).unwrap();
        crate::vfs::remove_file(&file).unwrap();
        assert!(!a.list().iter().any(|e| e.id == x));
        assert!(gone_of(&lib, "aaaa", &x) && view(&lib)[&x]["path"].0.is_null());
        assert!(
            !b.list().iter().any(|e| e.id == x),
            "the other device leaves it out too"
        );
        assert!(!lib.index().values().any(|e| e.id == x));
        // Written again later (its file back): here again.
        meta::commit(
            &lib.0,
            &dev("bbbb"),
            &Default::default(),
            vec![(x.clone(), "path".into(), "甲.xml".into())],
            &mut vec![],
        )
        .unwrap();
        crate::vfs::write(&file, &text).unwrap();
        assert!(a.list().iter().any(|e| e.id == x));
        assert!(b.list().iter().any(|e| e.id == x));
    }

    /// A file put back where one deleted outside the app was (a git branch
    /// switched back) is that page again: its id, pin and place.
    #[test]
    fn a_file_put_back_where_it_was_takes_its_id_again() {
        let lib = Lib::new("gone-back");
        let mut a = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let x = a.create_from(&doc("甲")).unwrap();
        let y = a.create_from(&doc("乙")).unwrap();
        a.set_pinned(&x, true).unwrap();
        a.move_in_tree(&x, None, None).unwrap();
        a.list();
        let (fx, fy) = (a.path(&x), a.path(&y));
        let (tx, ty) = (
            crate::vfs::read(&fx).unwrap(),
            crate::vfs::read(&fy).unwrap(),
        );
        let place = view(&lib)[&x]["root_order"].0.clone();
        assert!(place.is_string());
        let rel = a.index[&x].rel.clone();
        crate::vfs::remove_file(&fx).unwrap();
        crate::vfs::remove_file(&fy).unwrap();
        assert!(!a.list().iter().any(|e| e.id == x || e.id == y));
        assert_eq!(
            lib.dev_items("aaaa")["items"][&x]["gone"][0]["from"],
            serde_json::json!(rel)
        );
        // The same path: the same page, pinned and in its place.
        crate::vfs::write(&fx, &tx).unwrap();
        assert!(pinned(&mut a, &x));
        assert_eq!(view(&lib)[&x]["root_order"].0, place);
        assert!(!lib.index().values().any(|e| e.id == meta::path_id(&rel)));
        // Elsewhere: a new page.
        let moved = fy.with_file_name("丙.xml");
        crate::vfs::write(&moved, &ty).unwrap();
        let list = a.list();
        assert!(
            !list.iter().any(|e| e.id == y) && list.iter().any(|e| e.id == meta::path_id("丙.xml"))
        );
        crate::vfs::remove_file(&moved).unwrap();
        a.list();
        // Back where it was after 30 days: a new page too (its tombstone may be gone).
        meta::CLOCK.with(|c| c.set(Some(meta::now_ms() + meta::PURGED_KEPT_MS + 1)));
        crate::vfs::write(&fy, &ty).unwrap();
        let ry = a.index.get(&y).map(|m| m.rel.clone());
        let list = a.list();
        meta::CLOCK.with(|c| c.set(None));
        assert!(ry.is_none() && !list.iter().any(|e| e.id == y));
    }

    #[test]
    fn a_file_never_here_gets_no_tombstone() {
        let lib = Lib::new("gone-unseen");
        let mut a = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let x = a.create_from(&doc("甲")).unwrap();
        a.list();
        let file = a.path(&x);
        // This device never listed while the file was here: still on its way, for all it knows.
        crate::vfs::remove_file(&file).unwrap();
        let mut b = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("bbbb")).unwrap();
        assert!(!b.list().iter().any(|e| e.id == x));
        assert!(!gone_of(&lib, "bbbb", &x) && !view(&lib)[&x].contains_key("gone"));
        // Its file arrives: listed, nothing lost.
        crate::vfs::write(&file, "<title>甲</title>\n").unwrap();
        assert!(b.list().iter().any(|e| e.id == x));
    }

    #[test]
    fn a_placeholder_or_a_part_scan_is_not_a_deletion() {
        let lib = Lib::new("gone-not");
        let mut a = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let x = a.create_from(&doc("甲")).unwrap();
        let f = a.create_folder("夹", None).unwrap();
        let y = a.create_from_in(&doc("乙"), Some(&f)).unwrap();
        #[cfg(not(unix))]
        let _ = &y;
        a.list();
        a.list();
        // Only in iCloud now: a placeholder in its place.
        let file = a.path(&x);
        crate::vfs::remove_file(&file).unwrap();
        crate::vfs::write(layout::placeholder(&file).unwrap(), b"").unwrap();
        assert!(a.list().iter().any(|e| e.id == x));
        assert!(!gone_of(&lib, "aaaa", &x));
        // A folder that could not be read: the scan is not whole.
        #[cfg(unix)]
        {
            crate::vfs::remove_file(a.path(&y)).unwrap();
            let dir = lib.0.join("夹");
            let mut guard = PermGuard::new();
            guard.freeze(&dir, 0o000);
            a.list();
            guard.thaw();
            assert!(!gone_of(&lib, "aaaa", &y));
            // Read whole again: gone.
            a.list();
            assert!(gone_of(&lib, "aaaa", &y));
        }
    }

    /// Clean-up (sync.md 3.3), on a clock the test sets.
    #[test]
    fn records_never_arrived_go_after_thirty_days() {
        let lib = Lib::new("clean-arrive");
        drop(Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("aaaa")).unwrap());
        let t = crate::time::now_ms();
        let at = |days: u64, item: &str, path: &str| {
            meta::CLOCK.with(|c| c.set(Some(t - days * meta::DAY_MS)));
            meta::commit(
                &lib.0,
                &dev("aaaa"),
                &Default::default(),
                vec![
                    (item.into(), "path".into(), path.into()),
                    (item.into(), "pinned".into(), true.into()),
                ],
                &mut vec![],
            )
            .unwrap();
        };
        at(31, "old", "没来.xml");
        at(29, "young", "也没来.xml");
        at(31, "here", "在.xml");
        crate::vfs::write(lib.0.join("在.xml"), "<title>在</title>\n").unwrap();
        meta::CLOCK.with(|c| c.set(None));
        meta::clean_all(&lib.0, &dev("aaaa"), &mut vec![]).unwrap();
        let v = lib.dev_items("aaaa");
        assert!(v["items"].get("old").is_none(), "{v}");
        assert!(
            v["items"].get("young").is_some() && v["items"].get("here").is_some(),
            "{v}"
        );
    }

    #[test]
    fn tombstones_wait_for_every_active_device() {
        let lib = Lib::new("clean-tomb");
        drop(Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("aaaa")).unwrap());
        let t = crate::time::now_ms();
        let write = |days: u64, by: &str, changes: Vec<(&str, &str, serde_json::Value)>| {
            meta::CLOCK.with(|c| c.set(Some(t - days * meta::DAY_MS)));
            let changes = changes
                .into_iter()
                .map(|(a, b, c)| (a.to_string(), b.to_string(), c))
                .collect();
            meta::commit(&lib.0, &dev(by), &Default::default(), changes, &mut vec![]).unwrap();
        };
        // Long stopped: does not hold anything back.
        write(100, "cccc", vec![("c", "pinned", true.into())]);
        // Last wrote before the tombstone, but lately: has not seen it.
        write(40, "bbbb", vec![("b", "pinned", true.into())]);
        write(
            32,
            "aaaa",
            vec![
                ("gone-1", "path", "甲.xml".into()),
                ("gone-2", "path", "乙.xml".into()),
                ("empty", "pinned", true.into()),
            ],
        );
        write(
            31,
            "aaaa",
            vec![
                ("gone-1", "gone", serde_json::json!({ "at": 1 })),
                ("gone-1", "path", serde_json::Value::Null),
                ("empty", "pinned", serde_json::Value::Null),
            ],
        );
        write(29, "aaaa", vec![("gone-2", "purged", 1.into())]);
        meta::CLOCK.with(|c| c.set(None));
        let clean = || {
            meta::clean_all(&lib.0, &dev("aaaa"), &mut vec![]).unwrap();
            lib.dev_items("aaaa")
        };
        let v = clean();
        assert!(
            v["items"].get("gone-1").is_some() && v["items"].get("empty").is_some(),
            "bbbb has not seen them: {v}"
        );
        // Once bbbb writes again, it has.
        write(0, "bbbb", vec![("b", "reading", true.into())]);
        meta::CLOCK.with(|c| c.set(None));
        let v = clean();
        assert!(
            v["items"].get("gone-1").is_none() && v["items"].get("empty").is_none(),
            "{v}"
        );
        assert!(v["items"].get("gone-2").is_some(), "29 days: kept");
        assert!(!lib.index().values().any(|e| e.id == "gone-2"));
    }

    #[test]
    fn a_null_stays_while_another_device_still_holds_the_old_value() {
        let lib = Lib::new("clean-held");
        drop(Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("aaaa")).unwrap());
        let t = crate::time::now_ms();
        let write = |days: u64, by: &str, item: &str, field: &str, v: serde_json::Value| {
            meta::CLOCK.with(|c| c.set(Some(t - days * meta::DAY_MS)));
            meta::commit(
                &lib.0,
                &dev(by),
                &Default::default(),
                vec![(item.to_string(), field.to_string(), v)],
                &mut vec![],
            )
            .unwrap();
        };
        // bbbb pinned x; aaaa unpinned it later; bbbb has written since, but
        // to another shard, so its `pinned: true` for x is still in its files.
        write(40, "bbbb", "x", "pinned", true.into());
        write(35, "aaaa", "x", "pinned", serde_json::Value::Null);
        let other = (0..)
            .map(|n| format!("别片-{n}"))
            .find(|z| meta::shard_of(z) != meta::shard_of("x"))
            .unwrap();
        write(1, "bbbb", &other, "reading", true.into());
        meta::CLOCK.with(|c| c.set(None));
        meta::clean_all(&lib.0, &dev("aaaa"), &mut vec![]).unwrap();
        assert!(
            lib.dev_items("aaaa")["items"]["x"]["pinned"].is_array(),
            "the null keeps bbbb's true down"
        );
        let mut warnings = vec![];
        assert!(
            meta::load(&lib.0, "aaaa", &mut warnings)
                .get("x", "pinned")
                .is_none(),
            "x stays unpinned"
        );
        // Once bbbb writes x's shard again it drops the value it lost, and the null can go.
        meta::clean_all(&lib.0, &dev("bbbb"), &mut vec![]).unwrap();
        assert!(
            lib.dev_items("bbbb")["items"]
                .get("x")
                .is_none_or(|f| f.get("pinned").is_none())
        );
        meta::clean_all(&lib.0, &dev("aaaa"), &mut vec![]).unwrap();
        assert!(
            lib.dev_items("aaaa")["items"].get("x").is_none(),
            "{}",
            lib.dev_items("aaaa")
        );
        assert!(
            meta::load(&lib.0, "aaaa", &mut warnings)
                .get("x", "pinned")
                .is_none()
        );
    }

    #[test]
    fn tombstones_go_after_thirty_days() {
        let lib = Lib::new("tombstones");
        let mut s = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("aaaa")).unwrap();
        // Purged 31 days ago: the next write of its shard drops what this device said about it.
        let t = crate::time::now_ms();
        meta::CLOCK.with(|c| c.set(Some(t - 31 * meta::DAY_MS)));
        let x = s.create_from(&doc("甲")).unwrap();
        s.delete(&x, None).unwrap();
        s.purge(&x).unwrap();
        meta::CLOCK.with(|c| c.set(None));
        assert!(lib.dev_items("aaaa")["items"][&x]["purged"].is_array());
        let y = s.create_from(&doc("乙")).unwrap();
        s.set_pinned(&y, true).unwrap();
        // Another page of the same shard.
        let z = (0..)
            .map(|n| format!("同片-{n}"))
            .find(|z| meta::shard_of(z) == meta::shard_of(&x))
            .unwrap();
        meta::commit(
            &lib.0,
            &dev("aaaa"),
            &Default::default(),
            vec![(z.clone(), "pinned".into(), true.into())],
            &mut vec![],
        )
        .unwrap();
        let v = lib.dev_items("aaaa");
        assert!(
            v["items"].get(&x).is_none() && v["items"].get(&y).is_some(),
            "{v}"
        );
        assert!(s.list_trash().is_empty() && !s.list().iter().any(|e| e.id == x));
    }

    #[test]
    fn a_move_writes_the_moved_page_only() {
        let lib = Lib::new("fractional");
        let mut a = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let f = a.create_folder("夹", None).unwrap();
        let p: Vec<String> = (0..5)
            .map(|n| a.create_from_in(&doc(&format!("页{n}")), Some(&f)).unwrap())
            .collect();
        a.move_in_tree(&p[0], Some(&f), Some(&p[1])).unwrap();
        let mut b = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("bbbb")).unwrap();
        let start = in_order(&mut b, Some(&f));
        let file = |d: &str| lib.dev_items(d);
        let orders = |v: &serde_json::Value| -> Vec<String> {
            p.iter()
                .filter(|id| v["items"][*id].get("order").is_some())
                .cloned()
                .collect()
        };
        // A moves the first to the end, B the last to the front: each device's file names only its page.
        let last = start[4].clone();
        let before = file("aaaa");
        a.move_in_tree(&start[0], Some(&f), None).unwrap();
        let after = file("aaaa");
        let changed: Vec<&String> = p
            .iter()
            .filter(|id| before["items"][*id]["order"][0] != after["items"][*id]["order"][0])
            .collect();
        assert_eq!(changed, vec![&start[0]]);
        let front = in_order(&mut b, Some(&f))[0].clone();
        b.move_in_tree(&last, Some(&f), Some(&front)).unwrap();
        assert_eq!(orders(&file("bbbb")), vec![last.clone()]);
        let ia = in_order(&mut a, Some(&f));
        assert_eq!(ia, in_order(&mut b, Some(&f)));
        assert_eq!(ia, [&start[4..], &start[1..4], &start[..1]].concat());
        assert_eq!(
            orders(&file("aaaa")).len(),
            5,
            "created here: every page has its key from A"
        );
        // The same key on two devices: both order the pages by id.
        let key = file("aaaa")["items"][&start[0]]["order"][0].clone();
        let other = ia
            .iter()
            .find(|id| **id != start[0] && **id != last)
            .unwrap()
            .clone();
        meta::commit(
            &lib.0,
            &dev("cccc"),
            &Default::default(),
            vec![(other.clone(), "order".into(), key)],
            &mut vec![],
        )
        .unwrap();
        let (oa, ob) = (in_order(&mut a, Some(&f)), in_order(&mut b, Some(&f)));
        assert_eq!(oa, ob);
        let (i, j) = (
            oa.iter().position(|x| *x == start[0]).unwrap(),
            oa.iter().position(|x| *x == other).unwrap(),
        );
        assert_eq!(i < j, start[0] < other);
    }

    /// An older build's 收藏 (`starred`) by device `by`.
    fn old_star(lib: &Lib, by: &str, id: &str) {
        meta::commit(
            &lib.0,
            &dev(by),
            &Default::default(),
            vec![(
                id.to_string(),
                "starred".into(),
                1_700_000_000_000u64.into(),
            )],
            &mut vec![],
        )
        .unwrap();
    }
    /// What the device files say of `id`'s `pinned` and `starred`.
    fn pin_star(lib: &Lib, id: &str) -> (Option<serde_json::Value>, Option<serde_json::Value>) {
        let m = meta::load(&lib.0, "", &mut vec![]);
        (m.get(id, "pinned").cloned(), m.get(id, "starred").cloned())
    }

    /// 收藏 is 置顶 now (the maintainer, 2026-11-26): an older build's star
    /// reads as a pin, the next write says so and drops the star, and the
    /// star is not taken again: an unpin afterwards stays.
    #[test]
    fn an_older_builds_star_is_a_pin() {
        let lib = Lib::new("star-pin");
        let mut a = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let [x, y, z] = ["只收藏", "置顶又收藏", "别的"].map(|t| a.create_from(&doc(t)).unwrap());
        a.set_pinned(&y, true).unwrap();
        old_star(&lib, "bbbb", &x);
        old_star(&lib, "bbbb", &y);
        assert!(pinned(&mut a, &x) && pinned(&mut a, &y) && !pinned(&mut a, &z));
        assert!(a.list().iter().all(|e| e.meta.starred == 0));
        // Any write by this device writes it down.
        a.set_width(&z, PageWidth::Wide).unwrap();
        for id in [&x, &y] {
            assert_eq!(pin_star(&lib, id), (Some(true.into()), None), "{id}");
        }
        let fresh =
            |lib: &Lib| Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("cccc")).unwrap();
        assert!(pinned(&mut fresh(&lib), &x) && pinned(&mut fresh(&lib), &y));
        // Unpinned here, it stays unpinned: on reopening and for another device.
        a.set_pinned(&x, false).unwrap();
        drop(a);
        let mut a = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("aaaa")).unwrap();
        assert!(!pinned(&mut a, &x) && !pinned(&mut fresh(&lib), &x));
        // Taken again, it changes nothing.
        let before = view(&lib);
        a.set_width(&z, PageWidth::Full).unwrap();
        let after = view(&lib);
        assert_eq!(
            before.iter().filter(|(k, _)| **k != z).collect::<Vec<_>>(),
            after.iter().filter(|(k, _)| **k != z).collect::<Vec<_>>()
        );
        // An older build starring it again pins it again.
        old_star(&lib, "bbbb", &x);
        assert!(pinned(&mut a, &x));
    }

    /// Two older builds star a page each, two newer ones take the stars in
    /// and write: they write the same, and every device reads both pinned.
    #[test]
    fn stars_from_two_devices_are_taken_in_by_two() {
        let lib = Lib::new("star-two");
        let mut a = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let [x, y, z] = ["甲", "乙", "丙"].map(|t| a.create_from(&doc(t)).unwrap());
        old_star(&lib, "bbbb", &x);
        old_star(&lib, "cccc", &y);
        let mut d = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("dddd")).unwrap();
        assert!(
            pinned(&mut a, &x) && pinned(&mut a, &y) && pinned(&mut d, &x) && pinned(&mut d, &y)
        );
        a.set_width(&z, PageWidth::Wide).unwrap();
        d.set_width(&z, PageWidth::Full).unwrap();
        for id in [&x, &y] {
            assert_eq!(pin_star(&lib, id), (Some(true.into()), None), "{id}");
        }
        let mut e = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("eeee")).unwrap();
        assert!(pinned(&mut e, &x) && pinned(&mut e, &y) && !pinned(&mut e, &z));
        // Once each has written, neither has anything more to write.
        let before = view(&lib);
        a.set_pinned(&x, true).unwrap();
        d.set_pinned(&y, true).unwrap();
        assert_eq!(view(&lib), before);
    }

    /// FORMAT 4's `index.json` (one file, no device stamps): the same.
    #[test]
    fn a_format_4_star_is_a_pin() {
        let lib = Lib::new("star-v4");
        STAY_4.with(|k| k.set(true));
        let mut s = lib.open();
        let [x, z] = ["甲", "乙"].map(|t| s.create_from(&doc(t)).unwrap());
        drop(s);
        let file = lib.0.join(".delu/library/index.json");
        let mut disk: serde_json::Value = reread(&file).unwrap();
        for (_, e) in disk.as_object_mut().unwrap() {
            if e["id"] == x.as_str() {
                e["starred"] = 5.into();
            }
        }
        crate::vfs::write(&file, serde_json::to_vec(&disk).unwrap()).unwrap();
        let mut s = lib.open();
        assert!(pinned(&mut s, &x) && !pinned(&mut s, &z));
        s.set_width(&z, PageWidth::Wide).unwrap();
        let text = String::from_utf8(crate::vfs::read(&file).unwrap()).unwrap();
        assert!(
            !text.contains("starred") && text.contains("pinned"),
            "{text}"
        );
        STAY_4.with(|k| k.set(false));
    }

    /// 置顶's order (`crate::pins`). A 0.1.14 library (FORMAT 4): its pins first, as 0.1.14 listed them
    /// (last changed first), then its 收藏, latest first, also once the 收藏时间 are written away
    /// (read again from `index.json.v4`). A new pin goes on top; a place is a key of the moved pin's
    /// own, which another device reads the same; 取消置顶 drops it.
    #[test]
    fn pins_keep_an_order_of_their_own() {
        let lib = Lib::new("pin-order");
        STAY_4.with(|k| k.set(true));
        let mut s = lib.open();
        let [p1, p2, st1, st2, both, n] = ["钉一", "钉二", "藏一", "藏二", "都有", "新的"]
            .map(|t| s.create_from(&doc(t)).unwrap());
        drop(s);
        let file = lib.0.join(".delu/library/index.json");
        let mut disk: serde_json::Value = reread(&file).unwrap();
        for (_, e) in disk.as_object_mut().unwrap() {
            let id = e["id"].as_str().unwrap().to_string();
            // p2 changed last; st2 starred later than st1
            let (pin, star, modified) = [
                (&p1, true, 0, 10),
                (&p2, true, 0, 20),
                (&st1, false, 1_600_000_000_000u64, 30),
                (&st2, false, 1_650_000_000_000, 5),
                (&both, true, 1_000, 15),
            ]
            .into_iter()
            .find(|r| *r.0 == id)
            .map_or((false, 0, 1), |r| (r.1, r.2, r.3));
            e["pinned"] = pin.into();
            e["modified"] = modified.into();
            if star > 0 {
                e["starred"] = star.into();
            }
        }
        crate::vfs::write(&file, serde_json::to_vec(&disk).unwrap()).unwrap();
        STAY_4.with(|k| k.set(false));
        let order = |s: &mut Store| {
            crate::pins::sorted(&s.list())
                .into_iter()
                .map(|e| e.id.clone())
                .collect::<Vec<String>>()
        };
        let mut s = lib.open();
        assert_eq!(
            order(&mut s),
            [
                p2.clone(),
                both.clone(),
                p1.clone(),
                st2.clone(),
                st1.clone()
            ]
        );
        // the next write drops `starred`: the order stands, from `index.json.v4`
        s.set_width(&n, PageWidth::Wide).unwrap();
        assert!(
            meta::load(&lib.0, "", &mut vec![])
                .get(&st1, "starred")
                .is_none()
        );
        drop(s);
        let mut s = lib.open();
        assert_eq!(
            order(&mut s),
            [
                p2.clone(),
                both.clone(),
                p1.clone(),
                st2.clone(),
                st1.clone()
            ]
        );
        // a new pin: on top
        let list = s.list();
        let key = crate::pins::top_key(&crate::pins::sorted(&list));
        s.set_pin(&n, Some(Some(key))).unwrap();
        assert_eq!(
            order(&mut s),
            [
                n.clone(),
                p2.clone(),
                both.clone(),
                p1.clone(),
                st2.clone(),
                st1.clone()
            ]
        );
        // st1 dragged under n: the first place among the unplaced places them all, in the order shown
        let list = s.list();
        let shown: Vec<(&str, Option<&str>)> = [&n, &st1, &p2, &both, &p1, &st2]
            .iter()
            .map(|id| {
                let e = list.iter().find(|e| &e.id == *id).unwrap();
                (e.id.as_str(), e.meta.pin_order.as_deref())
            })
            .collect();
        let writes = crate::pins::keys_for(&shown);
        assert_eq!(writes.len(), 5, "n keeps its key");
        for (id, k) in writes {
            s.set_pin(&id, Some(Some(k))).unwrap();
        }
        assert_eq!(
            order(&mut s),
            [
                n.clone(),
                st1.clone(),
                p2.clone(),
                both.clone(),
                p1.clone(),
                st2.clone()
            ]
        );
        // then one move writes the moved pin alone
        let list = s.list();
        let shown: Vec<(&str, Option<&str>)> = [&n, &st1, &both, &p2, &p1, &st2]
            .iter()
            .map(|id| {
                let e = list.iter().find(|e| &e.id == *id).unwrap();
                (e.id.as_str(), e.meta.pin_order.as_deref())
            })
            .collect();
        let writes = crate::pins::keys_for(&shown);
        assert_eq!(writes.len(), 1);
        let before = view(&lib);
        for (id, k) in writes {
            s.set_pin(&id, Some(Some(k))).unwrap();
        }
        let after = view(&lib);
        let changed: Vec<(&String, &String)> = after
            .iter()
            .flat_map(|(id, f)| f.iter().map(move |(k, w)| (id, k, w)))
            .filter(|(id, k, w)| before.get(*id).and_then(|b| b.get(*k)) != Some(*w))
            .map(|(id, k, _)| (id, k))
            .collect();
        assert_eq!(changed.len(), 1, "{changed:?}");
        assert_eq!(changed[0].1, "pin_order");
        // another device, and this one again: the same order
        let mut b = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("bbbb")).unwrap();
        assert_eq!(
            order(&mut b),
            [
                n.clone(),
                st1.clone(),
                both.clone(),
                p2.clone(),
                p1.clone(),
                st2.clone()
            ]
        );
        drop(s);
        let mut s = lib.open();
        assert_eq!(
            order(&mut s),
            [
                n.clone(),
                st1.clone(),
                both.clone(),
                p2.clone(),
                p1.clone(),
                st2.clone()
            ]
        );
        // 取消置顶 drops its place; pinned again it is new, on top
        s.set_pinned(&p1, false).unwrap();
        assert!(
            meta::load(&lib.0, "", &mut vec![])
                .get(&p1, "pin_order")
                .is_none()
        );
        let key = crate::pins::top_key(&crate::pins::sorted(&s.list()));
        s.set_pin(&p1, Some(Some(key))).unwrap();
        assert_eq!(
            order(&mut b),
            [
                p1.clone(),
                n.clone(),
                st1.clone(),
                both.clone(),
                p2.clone(),
                st2.clone()
            ]
        );
    }

    /// The old layout's `index.json` (FORMAT 3), moved to real folders: the same.
    #[test]
    fn a_format_3_star_is_a_pin() {
        let lib = Lib::new("star-v3");
        let mut old = Old::new(&lib, 3);
        let [x, y, z] = ["甲", "乙", "丙"].map(|t| old.doc(t, Meta::default()));
        old.index.get_mut(&y).unwrap().pinned = true;
        old.write();
        // `Meta` writes no `starred` any more: put it in as an older build had it.
        let file = lib.0.join("index.json");
        let mut index: serde_json::Value = reread(&file).unwrap();
        for id in [&x, &y] {
            index[id.as_str()]["starred"] = 5.into();
        }
        crate::vfs::write(&file, serde_json::to_vec(&index).unwrap()).unwrap();
        let mut s = lib.migrated();
        let list = s.list();
        let by = |t: &str| list.iter().find(|e| e.title == t).unwrap().meta.pinned;
        assert!(by("甲") && by("乙") && !by("丙"));
        let _ = z;
    }

    #[test]
    fn devices_merge_field_by_field() {
        let lib = Lib::new("devices");
        let mut a = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let x = a.create_from(&doc("共享")).unwrap();
        let mut b = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("bbbb")).unwrap();
        assert!(b.list().iter().any(|e| e.id == x));
        // Different fields of one document: both stay.
        a.set_pinned(&x, true).unwrap();
        b.set_width(&x, PageWidth::Wide).unwrap();
        let mut c = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("cccc")).unwrap();
        let m = c.list().into_iter().find(|e| e.id == x).unwrap().meta;
        assert!(m.pinned && m.width == PageWidth::Wide);
        // One field: the later write wins, and the earlier device's file drops it on its next write.
        b.set_pinned(&x, false).unwrap();
        assert!(
            !c.list()
                .into_iter()
                .find(|e| e.id == x)
                .unwrap()
                .meta
                .pinned
        );
        a.set_width(&x, PageWidth::Standard).unwrap();
        let file = |d: &str| lib.dev_text(d);
        assert!(!file("aaaa").contains("pinned") && file("bbbb").contains("pinned"));
        // A store that read before another device wrote does not undo it with what it read.
        let y = a.create_from(&doc("另一篇")).unwrap();
        b.list();
        a.set_pinned(&y, true).unwrap();
        b.set_width(&y, PageWidth::Wide).unwrap();
        let m = c.list().into_iter().find(|e| e.id == y).unwrap().meta;
        assert!(m.pinned && m.width == PageWidth::Wide);
        // The top-level folder's own settings, each field on its own.
        let mut st = a.settings();
        st.set_history_limit(9);
        a.save_settings(&st).unwrap();
        b.list();
        assert_eq!(b.settings().history_limit(), 9);
        let mut st = a.settings();
        st.set_trash_days(7);
        a.save_settings(&st).unwrap();
        b.list();
        assert_eq!(
            (b.settings().trash_days(), b.settings().history_limit()),
            (7, 9)
        );
        // Renamed on one device, the others follow.
        a.rename(&x, "改名").unwrap();
        assert_eq!(
            c.list().into_iter().find(|e| e.id == x).unwrap().meta.rel,
            "改名.xml"
        );
    }

    #[test]
    fn devices_agree_on_files_found_and_wait_for_files_on_their_way() {
        let lib = Lib::new("found");
        let mut a = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("aaaa")).unwrap();
        a.list();
        crate::vfs::write(lib.0.join("外来.md"), "# 外来\n").unwrap();
        let mut b = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("bbbb")).unwrap();
        let id = |s: &mut Store| s.list().into_iter().find(|e| e.title == "外来").unwrap().id;
        assert_eq!(id(&mut a), id(&mut b));
        // Another device's entry for a file not synced here yet keeps its settings.
        meta::commit(
            &lib.0,
            &dev("cccc"),
            &Default::default(),
            vec![
                ("late".into(), "path".into(), "晚到.xml".into()),
                ("late".into(), "pinned".into(), true.into()),
            ],
            &mut vec![],
        )
        .unwrap();
        a.list();
        let x = a.create_from(&doc("触发写入")).unwrap();
        a.set_pinned(&x, true).unwrap();
        assert!(!a.list().iter().any(|e| e.id == "late"));
        // Listed again with nothing changed: still read back in, not forgotten.
        a.list();
        assert!(!a.list().iter().any(|e| e.id == "late"));
        crate::vfs::write(lib.0.join("晚到.xml"), "<title>晚到</title>\n").unwrap();
        let late = a.list().into_iter().find(|e| e.id == "late").unwrap();
        assert!(late.meta.pinned);
        // Deleted in the app: gone for every device, even before the file is.
        a.delete(&x, None).unwrap();
        assert_eq!(meta::load(&lib.0, "", &mut vec![]).get(&x, "path"), None);
    }

    /// What sync carries of device `by` in `from` to `to`, as another device gets it: how many files.
    fn carry(from: &Lib, to: &Lib, by: &str) -> usize {
        let mut sent = 0;
        let mut dirs = vec![from.0.clone()];
        while let Some(dir) = dirs.pop() {
            for e in crate::vfs::read_dir(&dir).unwrap().flatten() {
                let (p, rel) = (e.path(), e.path());
                if p.fs_is_dir() {
                    dirs.push(p);
                    continue;
                }
                let rel = rel.strip_prefix(&from.0).unwrap().to_str().unwrap();
                let own = rel.starts_with(".delu/");
                if !delu_annot::is_synced(rel) || (own && !rel.contains(by)) {
                    continue;
                }
                let (there, bytes) = (to.0.join(rel), crate::vfs::read(&p).unwrap());
                if crate::vfs::read(&there).ok().as_ref() != Some(&bytes) {
                    crate::vfs::create_dir_all(there.parent().unwrap()).unwrap();
                    crate::vfs::write(&there, &bytes).unwrap();
                    sent += 1;
                }
            }
        }
        sent
    }

    /// A made-up library of 100 notes, as device `aaaa` has listed it. Each note is years old.
    fn library_of_another(name: &str) -> (Lib, Store) {
        let lib = Lib::new(name);
        let dir = lib.0.join("Trial");
        crate::vfs::create_dir_all(&dir).unwrap();
        for n in 1..=100 {
            let p = dir.join(format!("Made-up note {n:03}.md"));
            crate::vfs::write(&p, format!("# Made-up note {n:03}\n\nWords.\n")).unwrap();
            let f = std::fs::File::options().write(true).open(&p).unwrap();
            f.set_modified(UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000 + n))
                .unwrap();
        }
        let mut a = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("aaaa")).unwrap();
        a.list();
        (lib, a)
    }

    /// How many files device `d` keeps for the others in `lib`: each is an upload.
    fn own_files_of(lib: &Lib, d: &str) -> usize {
        crate::vfs::read_dir(meta::dir(&lib.0).join(d)).map_or(0, |files| {
            files
                .flatten()
                .filter(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    delu_annot::is_synced(&format!(".delu/library/meta/{d}/{name}"))
                })
                .count()
        })
    }

    /// Notes that only arrived are no news to the other devices, so a device that opens its
    /// library after they came writes nothing about them.
    #[test]
    fn opening_after_notes_arrived_writes_nothing_to_send() {
        let (x, _a) = library_of_another("arrived-from");
        let y = Lib::new("arrived-to");
        let open = || Store::open_as(y.0.clone(), &library_key(&y.0), dev("bbbb")).unwrap();
        open().list();
        carry(&x, &y, "aaaa");
        let mut b = open();
        assert_eq!(
            b.list().iter().filter(|e| e.meta.folder.is_none()).count(),
            100
        );
        assert_eq!(own_files_of(&y, "bbbb"), 0, "listing");
        open().list();
        assert_eq!(own_files_of(&y, "bbbb"), 0, "opening again");
    }

    /// A note can arrive before what its device recorded about it (a round sends the notes first
    /// and at most 50 of the app's own files). It keeps the day it was made, on both devices.
    #[test]
    fn a_note_that_arrives_before_its_record_keeps_its_date() {
        let (x, mut a) = library_of_another("dates-from");
        let y = Lib::new("dates-to");
        let mut b = Store::open_as(y.0.clone(), &library_key(&y.0), dev("bbbb")).unwrap();
        carry(&x, &y, "no device");
        b.list();
        carry(&x, &y, "aaaa");
        carry(&y, &x, "bbbb");
        for s in [&mut a, &mut b] {
            let new = |e: &&Entry| e.meta.folder.is_none() && e.meta.created > 1_600_001_000;
            assert_eq!(s.list().iter().filter(new).count(), 0);
        }
    }

    /// A date a device recorded stands over any file time: a copy dated 1970 does not make it
    /// older, one dated ahead does not move it either.
    #[test]
    fn a_found_file_never_dates_a_note_its_maker_recorded() {
        for (name, wrong) in [("from-1970", 0), ("clock-ahead", now() + 400 * 86_400)] {
            let (x, y) = (Lib::new(name), Lib::new("found-there"));
            let mut a = Store::open_as(x.0.clone(), &library_key(&x.0), dev("aaaa")).unwrap();
            let id = a.create_markdown(&doc("甲"), "").unwrap();
            a.list();
            let made = a.index[&id].created;
            let mut b = Store::open_as(y.0.clone(), &library_key(&y.0), dev("bbbb")).unwrap();
            carry(&x, &y, "no device");
            let rel = a.index[&id].rel.clone();
            crate::vfs::set_modified(&y.0.join(&rel), wrong).unwrap();
            b.list();
            carry(&x, &y, "aaaa");
            carry(&y, &x, "bbbb");
            for s in [&mut a, &mut b] {
                let list = s.list();
                assert_eq!(list.len(), 1, "{name}");
                assert_eq!(list[0].meta.created, made, "{name}");
            }
        }
    }

    /// A new file under the name of a note in the Trash has its own day, not that note's.
    #[test]
    fn a_new_file_under_a_trashed_notes_name_has_its_own_day() {
        let lib = Lib::new("name-again");
        let p = lib.0.join("note.md");
        let put = |t: u64| {
            crate::vfs::create_dir_all(&lib.0).unwrap();
            crate::vfs::write(&p, "x\n").unwrap();
            crate::vfs::set_modified(&p, t).unwrap();
        };
        put(1_600_000_000);
        let mut s = lib.open();
        assert_eq!(s.list()[0].meta.created, 1_600_000_000);
        s.trash_files(&["note.md"]).1.unwrap();
        assert!(s.list().is_empty());
        put(1_700_000_000);
        assert_eq!(s.list()[0].meta.created, 1_700_000_000);
        let again = lib.open().list();
        assert_eq!(again[0].meta.created, 1_700_000_000);
        assert_eq!(again[0].meta.modified, 1_700_000_000);
    }

    /// Two devices that only found a note (git sync, another tool's folder) agree on the earlier
    /// day, and a file dated before 1990 does not count as the earlier one.
    #[test]
    fn of_two_found_dates_the_earlier_real_one_stands() {
        for (first, second, stands) in [
            (1_600_000_000, 1_700_000_000, 1_600_000_000),
            (1_700_000_000, 1_600_000_000, 1_600_000_000),
            (1_600_000_000, 0, 1_600_000_000),
        ] {
            let (x, y) = (Lib::new("found-once"), Lib::new("found-twice"));
            let found = |lib: &Lib, d: &str, t: u64| {
                let p = lib.0.join("note.md");
                crate::vfs::create_dir_all(&lib.0).unwrap();
                crate::vfs::write(&p, "x\n").unwrap();
                crate::vfs::set_modified(&p, t).unwrap();
                let mut s = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev(d)).unwrap();
                s.list();
                s
            };
            let (mut a, mut b) = (found(&x, "aaaa", first), found(&y, "bbbb", second));
            carry(&x, &y, "aaaa");
            carry(&y, &x, "bbbb");
            for s in [&mut a, &mut b] {
                assert_eq!(s.list()[0].meta.created, stands, "{first} {second}");
            }
        }
    }

    #[test]
    fn look_keeps_each_devices_field() {
        let lib = Lib::new("look");
        lib.open();
        meta::commit(
            &lib.0,
            &dev("other"),
            &Default::default(),
            vec![(
                meta::FOLDER_ITEM.into(),
                "look.doc_family".into(),
                "宋体".into(),
            )],
            &mut vec![],
        )
        .unwrap();
        let mut look = Store::look_at(&lib.0);
        assert_eq!(look.doc_family.as_deref(), Some("宋体"));
        look.theme = Some("纸".into());
        Store::save_look_at(&lib.0, &look).unwrap();
        // The other device's later font and this one's theme both stay.
        meta::commit(
            &lib.0,
            &dev("other"),
            &Default::default(),
            vec![(
                meta::FOLDER_ITEM.into(),
                "look.doc_family".into(),
                "黑体".into(),
            )],
            &mut vec![],
        )
        .unwrap();
        let look = Store::look_at(&lib.0);
        assert_eq!(
            (look.theme.as_deref(), look.doc_family.as_deref()),
            (Some("纸"), Some("黑体"))
        );
    }

    /// The first look saved where the old preferences.json already says the same
    /// (it is the settings file the app just wrote, under DELU_HOME) keeps
    /// every field: the next launch reads only the saved look.
    #[test]
    fn first_look_saved_keeps_fields_the_old_preferences_share() {
        let lib = Lib::new("look-first");
        lib.open();
        let look = FolderLook {
            theme: Some("notion".into()),
            feishu: Some(false),
            doc_family: Some("LXGW WenKai".into()),
            doc_size: Some(String::new()),
        };
        crate::vfs::write(
            lib.0.join(INTERNAL).join("preferences.json"),
            r#"{"theme":"notion","feishu":false,"doc_family":"LXGW WenKai"}"#,
        )
        .unwrap();
        Store::save_look_at(&lib.0, &look).unwrap();
        crate::vfs::write(lib.0.join(INTERNAL).join("preferences.json"), "{}").unwrap();
        assert_eq!(Store::look_at(&lib.0), look);
    }

    #[test]
    fn corrupt_index_falls_back_to_backup() {
        let lib = Lib::new("corrupt");
        let mut s = lib.open();
        let id = s.create_from(&doc("一")).unwrap();
        s.set_pinned(&id, true).unwrap();
        // The second write left the first (pinned: false) as the backup;
        // one more makes the backup pinned too.
        s.set_width(&id, PageWidth::Wide).unwrap();
        let shard = lib.dev_file(&device().id, &id);
        crate::vfs::write(&shard, b"{ not json").unwrap();
        let mut s = lib.open();
        assert_eq!(s.warnings.len(), 1, "{:?}", s.warnings);
        assert!(s.warnings[0].contains("restored from backup"));
        assert!(s.list()[0].meta.pinned);
        // The damaged file is kept for inspection, not overwritten.
        let name = shard.file_name().unwrap().to_string_lossy().into_owned();
        let kept = crate::vfs::read_dir(shard.parent().unwrap())
            .unwrap()
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with(&format!("{name}.corrupt-"))
            })
            .count();
        assert_eq!(kept, 1);
        // Put back, for the next write to start from.
        assert!(lib.index().values().any(|a| a.pinned));
    }

    #[test]
    fn corrupt_index_without_backup_still_lists_documents() {
        let lib = Lib::new("nobak");
        let mut s = lib.open();
        let id = s.create_from(&doc("一")).unwrap();
        let shard = lib.dev_file(&device().id, &id);
        crate::vfs::write(&shard, b"garbage").unwrap();
        let _ = crate::vfs::remove_file(with_suffix(&shard, ".bak"));
        let mut s = lib.open();
        assert!(s.warnings[0].contains("no usable backup"));
        assert_eq!(s.list().len(), 1);
    }

    #[test]
    fn pages_with_children_become_folders_in_their_old_order() {
        // A FORMAT 1 library: 父 holds 子一 (older) and 子二 (newer).
        let lib = Lib::new("migrate");
        let mut old = Old::new(&lib, 1);
        let p = old.doc("父", Meta::default());
        let a = old.doc(
            "子一",
            Meta {
                parent: Some(p.clone()),
                created: 100,
                ..Default::default()
            },
        );
        let b = old.doc(
            "子二",
            Meta {
                parent: Some(p.clone()),
                created: 200,
                ..Default::default()
            },
        );
        old.write();
        let mut s = lib.migrated();
        let list = s.list();
        let folder = list
            .iter()
            .find(|e| e.meta.folder.as_deref() == Some("父"))
            .expect("父 became a folder");
        assert!(folder.meta.parent.is_none());
        let mut inside: Vec<&Entry> = list
            .iter()
            .filter(|e| e.meta.parent.as_deref() == Some(folder.id.as_str()))
            .collect();
        inside.sort_by_key(|e| (e.meta.place(), e.id.clone()));
        let titles: Vec<&str> = inside.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(
            titles,
            ["父", "子一", "子二"],
            "the page first, then its children oldest first"
        );
        assert_eq!(
            inside.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(),
            [p.as_str(), a.as_str(), b.as_str()]
        );
        assert!(lib.0.join("父/父.xml").fs_is_file() && lib.0.join("父/子一.xml").fs_is_file());
    }

    #[test]
    fn newer_format_is_refused() {
        // A newer build may have changed what the index means (folders, FORMAT 2):
        // opening it here could misread and then rewrite it, so it is refused.
        let lib = Lib::new("format");
        drop(lib.open());
        crate::vfs::write(
            lib.0.join(".delu/library/format.json"),
            format!("{{\"format\": {}}}", FORMAT + 1),
        )
        .unwrap();
        let err = Store::open_at(lib.0.clone())
            .err()
            .expect("a newer library must not open");
        assert!(err.to_string().contains("newer version"));
    }

    #[test]
    fn trash_round_trip() {
        let lib = Lib::new("trash");
        let mut s = lib.open();
        // Only folders hold pages: a folder goes to the trash with what is in it.
        let a = s.create_folder("父", None).unwrap();
        let b = s.create_from(&doc("子")).unwrap();
        s.set_parent(&b, Some(&a)).unwrap();
        s.delete(&b, Some(&a)).unwrap();
        s.delete(&a, None).unwrap();
        assert!(s.list().is_empty());
        let t = s.list_trash();
        assert_eq!(t.len(), 1, "the page rides along with its folder");
        assert_eq!(t[0].title, "父");
        let mut s = lib.open();
        assert!(!s.restore(&a).unwrap());
        let list = s.list();
        assert_eq!(list.len(), 2);
        assert_eq!(
            list.iter()
                .find(|e| e.id == b)
                .unwrap()
                .meta
                .parent
                .as_deref(),
            Some(a.as_str())
        );
        assert!(s.list_trash().is_empty());
    }

    /// `trash_files` for one.
    fn trash_file(s: &mut Store, rel: &str) -> Result<()> {
        s.trash_files(&[rel]).1
    }

    /// Files another app removed go to the 回收站 in one go: each list is written once however
    /// many there are, also for files that were deleted before. One that cannot move stops the
    /// rest, and nothing is lost: they go the next time.
    #[test]
    fn files_removed_elsewhere_are_written_down_once() {
        let lib = Lib::new("trash-files");
        let mut s = lib.open();
        let names: Vec<String> = (0..300).map(|i| format!("sub/{i}.md")).collect();
        let rels: Vec<&str> = names.iter().map(String::as_str).collect();
        let make = |s: &mut Store| {
            crate::vfs::create_dir_all(lib.0.join("sub")).unwrap();
            for rel in &rels {
                crate::vfs::write(lib.0.join(rel), format!("{rel}\n")).unwrap();
            }
            s.list();
        };
        for round in 0..2 {
            make(&mut s);
            SYNCED_WRITES.with(|n| n.set(0));
            let (gone, r) = s.trash_files(&rels);
            r.unwrap();
            assert!(gone.iter().all(|gone| *gone), "round {round}");
            let writes = SYNCED_WRITES.with(|n| n.get());
            // At most each shard three times (what was there moving aside, the 回收站, the
            // index) and the local state; one file at a time would be 600 and more.
            let most = 3 * usize::from(meta::SHARDS) + 4;
            assert!(writes <= most, "round {round}: {writes} synced writes");
            assert!(!lib.0.join("sub").fs_exists());
        }
        assert_eq!(s.list_trash().len(), 600);
        assert!(lib.open().list().is_empty());
    }

    /// Another case of a page's name is its own file on a disk that ignores case: when the page
    /// cannot move, that path must not remove it for good.
    #[test]
    fn a_page_that_cannot_move_is_not_removed_under_another_case() {
        let lib = Lib::new("trash-files-case");
        let mut s = lib.open();
        crate::vfs::write(lib.0.join("Plan.md"), "the plan\n").unwrap();
        s.list();
        let ignores_case = lib.0.join("plan.md").fs_is_file();
        let id = s.ids_at("Plan.md").remove(0);
        // Its name is taken in the Trash, so it cannot go.
        crate::vfs::write(s.trash_dir().join(format!("{id}.md")), "other\n").unwrap();
        let (gone, r) = s.trash_files(&["Plan.md", "plan.md"]);
        assert!(r.is_err());
        assert_eq!(gone, [false, !ignores_case]);
        let text = crate::vfs::read_to_string(lib.0.join("Plan.md")).unwrap();
        assert_eq!(text, "the plan\n");
    }

    /// Stopped half way (a file that cannot move), the ones gone are in the 回收站, the rest are
    /// still there with their words, and the next try takes them.
    #[cfg(unix)]
    #[test]
    fn files_removed_elsewhere_stopped_half_way_lose_nothing() {
        let lib = Lib::new("trash-files-stopped");
        let mut s = lib.open();
        for rel in ["a/one.md", "b/two.md", "c/three.md"] {
            let at = lib.0.join(rel);
            crate::vfs::create_dir_all(at.parent().unwrap()).unwrap();
            crate::vfs::write(&at, format!("{rel}\n")).unwrap();
        }
        s.list();
        let mut guard = PermGuard::new();
        guard.freeze(&lib.0.join("b"), 0o555);
        let rels = ["a/one.md", "b/two.md", "c/three.md"];
        let (gone, r) = s.trash_files(&rels);
        guard.thaw();
        assert!(r.is_err());
        assert_eq!(gone, [true, false, false]);
        for rel in &rels[1..] {
            let text = crate::vfs::read_to_string(lib.0.join(rel)).unwrap();
            assert_eq!(text, format!("{rel}\n"));
        }
        let mut s = lib.open();
        assert_eq!(s.list_trash().len(), 1);
        let (gone, r) = s.trash_files(&rels[1..]);
        r.unwrap();
        assert_eq!(gone, [true, true]);
        assert_eq!(s.list_trash().len(), 3);
        let mut kept: Vec<String> = crate::vfs::read_dir(s.trash_dir())
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "md"))
            .map(|e| crate::vfs::read_to_string(e.path()).unwrap())
            .collect();
        kept.sort();
        assert_eq!(kept, ["a/one.md\n", "b/two.md\n", "c/three.md\n"]);
    }

    /// A file another app removed from the folder a mirror copies: a note goes to the Trash, as
    /// often as it happens to one path, and anything else is removed.
    #[test]
    fn a_file_removed_elsewhere_goes_to_the_trash() {
        let lib = Lib::new("trash-file");
        let mut s = lib.open();
        crate::vfs::create_dir_all(lib.0.join("sub")).unwrap();
        let (note, pic) = (lib.0.join("sub/theirs.md"), lib.0.join("sub/pic.png"));
        crate::vfs::write(&pic, "p").unwrap();
        trash_file(&mut s, "sub/pic.png").unwrap();
        assert!(!pic.fs_exists());
        // Not listed yet when it goes: the library looks first.
        crate::vfs::create_dir_all(lib.0.join("sub")).unwrap();
        crate::vfs::write(&note, "their words\n").unwrap();
        trash_file(&mut s, "sub/theirs.md").unwrap();
        assert!(!note.fs_exists());
        // Made again and removed again, by a rescan and then in the app.
        crate::vfs::create_dir_all(lib.0.join("sub")).unwrap();
        crate::vfs::write(&note, "their words, again\n").unwrap();
        trash_file(&mut s, "sub/theirs.md").unwrap();
        assert!(!note.fs_exists());
        crate::vfs::create_dir_all(lib.0.join("sub")).unwrap();
        crate::vfs::write(&note, "a third time\n").unwrap();
        s.list();
        let id = s.ids_at("sub/theirs.md").remove(0);
        s.delete(&id, None).unwrap();
        // A picture is not kept beside the pages.
        assert!(!s.trash_dir().join("shared").fs_exists());
        assert!(!note.fs_exists());
        let t = s.list_trash();
        assert_eq!(t.len(), 3);
        assert!(!s.restore(&id).unwrap());
        assert_eq!(crate::vfs::read_to_string(&note).unwrap(), "a third time\n");
        assert!(trash_file(&mut s, "../out.md").is_err());
    }

    /// A folder another app renamed or removed is not left behind: the mirror's directories are
    /// only what its files need, and the library would list an empty one.
    #[test]
    fn a_folder_emptied_elsewhere_is_no_longer_listed() {
        let lib = Lib::new("trash-file-folder");
        let mut s = lib.open();
        for rel in ["sub/deep/c.md", "sub/same.md", "kept/a.md", "kept/b.md"] {
            let at = lib.0.join(rel);
            crate::vfs::create_dir_all(at.parent().unwrap()).unwrap();
            crate::vfs::write(&at, "their words\n").unwrap();
        }
        let folders = |s: &mut Store| {
            let mut names: Vec<String> = s
                .list()
                .into_iter()
                .filter(|e| e.meta.folder.is_some())
                .map(|e| e.title)
                .collect();
            names.sort();
            names
        };
        assert_eq!(folders(&mut s), ["deep", "kept", "sub"]);
        for rel in ["sub/deep/c.md", "sub/same.md", "kept/a.md"] {
            trash_file(&mut s, rel).unwrap();
        }
        assert_eq!(folders(&mut s), ["kept"]);
        assert_eq!(folders(&mut lib.open()), ["kept"]);
        assert_eq!(s.list_trash().len(), 3);
    }

    /// A file found on disk has the id its path gives it: made again after it was deleted, it
    /// is deleted again beside the older one, and each comes back under an id of its own.
    #[test]
    fn a_file_deleted_again_and_again_is_kept_each_time() {
        let lib = Lib::new("trash-again");
        let mut s = lib.open();
        let note = lib.0.join("a.md");
        let make = |s: &mut Store, text: &str| {
            crate::vfs::write(&note, text).unwrap();
            s.list();
            s.ids_at("a.md").remove(0)
        };
        let first = make(&mut s, "one\n");
        s.delete(&first, None).unwrap();
        // Made again, the older one brought back beside it, and both deleted, twice over.
        assert_eq!(make(&mut s, "two\n"), first);
        s.restore(&first).unwrap();
        assert_eq!(
            s.ids_at("a.md"),
            std::slice::from_ref(&first),
            "it keeps its id"
        );
        for round in 0..2 {
            let ids: BTreeSet<String> = s.list().into_iter().map(|e| e.id).collect();
            assert_eq!(ids.len(), 2, "round {round}: {ids:?}");
            for id in &ids {
                s.delete(id, None).unwrap();
            }
            let trash = s.list_trash();
            assert_eq!(trash.len(), 2, "round {round}");
            for t in trash {
                s.restore(&t.id).unwrap();
            }
            assert!(s.list_trash().is_empty(), "round {round}");
        }
        let mut texts: Vec<String> = s
            .list()
            .iter()
            .map(|e| crate::vfs::read_to_string(lib.0.join(&e.meta.rel)).unwrap())
            .collect();
        texts.sort();
        assert_eq!(texts, ["one\n", "two\n"]);

        // Also when the new file has not been listed yet.
        let lib = Lib::new("trash-unlisted");
        let mut s = lib.open();
        let note = lib.0.join("a.md");
        crate::vfs::write(&note, "one\n").unwrap();
        s.list();
        s.delete(&first, None).unwrap();
        crate::vfs::write(&note, "two\n").unwrap();
        s.restore(&first).unwrap();
        s.list();
        assert_eq!(s.ids_at("a.md"), std::slice::from_ref(&first));
        assert_eq!(s.list().len(), 2);
    }

    /// A purge is not for good for an id: a file made again has it, and its deletion is in the
    /// 回收站 like any other, also once the purge mark is old enough to be forgotten.
    #[test]
    fn a_page_deleted_again_after_its_purge_is_in_the_trash() {
        for days in [0, 31] {
            let lib = Lib::new(&format!("trash-purged-{days}"));
            let note = lib.0.join("a.md");
            let mut s = lib.open();
            meta::CLOCK.with(|c| c.set(Some(crate::time::now_ms() - days * meta::DAY_MS)));
            crate::vfs::write(&note, "one\n").unwrap();
            s.list();
            let id = s.ids_at("a.md").remove(0);
            s.delete(&id, None).unwrap();
            s.purge(&id).unwrap();
            meta::CLOCK.with(|c| c.set(None));
            crate::vfs::write(&note, "two\n").unwrap();
            s.list();
            assert_eq!(
                s.ids_at("a.md"),
                std::slice::from_ref(&id),
                "the same id again"
            );
            s.delete(&id, None).unwrap();
            meta::clean_all(&lib.0, &device(), &mut vec![]).unwrap();
            let kept = lib.0.join(format!(".delu/library/trash/{id}.md"));
            assert!(kept.fs_is_file(), "{days} days");
            let mut s = lib.open();
            assert_eq!(s.list_trash().len(), 1, "{days} days");
            assert!(!s.restore(&id).unwrap());
            assert_eq!(crate::vfs::read_to_string(&note).unwrap(), "two\n");
        }
    }

    /// The id of a found file comes from its path alone, whatever the 回收站 holds.
    #[test]
    fn the_trash_does_not_change_the_id_of_a_found_file() {
        let (used, fresh) = (Lib::new("trash-used"), Lib::new("trash-fresh"));
        let (mut a, mut b) = (used.open(), fresh.open());
        crate::vfs::write(used.0.join("a.md"), "old\n").unwrap();
        a.list();
        let old = a.ids_at("a.md").remove(0);
        a.delete(&old, None).unwrap();
        for (lib, s) in [(&used, &mut a), (&fresh, &mut b)] {
            crate::vfs::write(lib.0.join("a.md"), "new\n").unwrap();
            s.list();
        }
        assert_eq!(a.ids_at("a.md"), b.ids_at("a.md"));
    }

    /// A page another app's text is about to replace is in History first.
    #[test]
    fn a_file_about_to_be_replaced_is_kept_in_history() {
        let lib = Lib::new("keep-file");
        let mut s = lib.open();
        crate::vfs::write(lib.0.join("mine.md"), "my words\n").unwrap();
        // Not listed yet: the library looks first.
        s.keep_file("mine.md").unwrap();
        crate::vfs::write(lib.0.join("mine.md"), "their words\n").unwrap();
        let id = s.ids_at("mine.md").remove(0);
        let v = s.versions(&id);
        assert_eq!(v.len(), 1);
        assert_eq!(s.version_text(&id, &v[0].name).unwrap(), "my words\n");
        // A picture has no History, and is not held back for it.
        crate::vfs::write(lib.0.join("pic.png"), "p").unwrap();
        s.keep_file("pic.png").unwrap();
    }

    /// 自动删除 after the chosen days, never past `TRASH_DAYS`.
    #[test]
    fn trash_keeps_pages_the_chosen_days() {
        let lib = Lib::new("trash-days");
        let mut s = lib.open();
        let (a, b) = (
            s.create_from(&doc("八天前")).unwrap(),
            s.create_from(&doc("六天前")).unwrap(),
        );
        s.delete(&a, None).unwrap();
        s.delete(&b, None).unwrap();
        s.trash.get_mut(&a).unwrap().deleted -= 8 * 86_400;
        s.trash.get_mut(&b).unwrap().deleted -= 6 * 86_400;
        s.save_trash().unwrap();
        assert_eq!(s.list_trash().len(), 2, "30 days by default");
        let mut st = s.settings();
        st.set_trash_days(7);
        s.save_settings(&st).unwrap();
        let t = s.list_trash();
        assert_eq!(
            t.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(),
            [b.as_str()]
        );
        let mut st = s.settings();
        st.set_trash_days(90);
        assert_eq!((st.trash_days(), st.trash_days), (TRASH_DAYS, None));
        st.set_trash_days(0);
        assert_eq!(st.trash_days(), 1);
    }

    /// A page a tree writer deleted is in this copy's 回收站 too, and comes back.
    #[test]
    fn trashed_by_a_tree_writer() {
        let lib = Lib::new("writertrash");
        let mut s = lib.open();
        let id = s.create_from(&doc("页")).unwrap();
        let _ = (s.list(), s.list_trash());
        let mut w = s.tree_writer();
        w.delete(&id, None).unwrap();
        assert_eq!(w.list_trash().len(), 1);
        assert!(s.trashed(&id));
        assert!(!s.restore(&id).unwrap());
        assert_eq!(s.list().len(), 1);
        assert!(!s.trashed(&id));
    }

    /// A 回收站 row knows what it was, so it shows the sidebar's icon for it:
    /// a folder, Markdown, a 画板, a page and its emoji.
    #[test]
    fn trash_entries_keep_their_kind() {
        let lib = Lib::new("trashkind");
        let mut s = lib.open();
        let f = s.create_folder("夹", None).unwrap();
        let d = s
            .create_from(&Document {
                icon: Some("🌱".into()),
                ..doc("页")
            })
            .unwrap();
        let plain = s.create_from(&doc("纯")).unwrap();
        let md = s.create_markdown(&doc("记"), "").unwrap();
        s.list();
        for id in [&f, &d, &plain, &md] {
            s.delete(id, None).unwrap();
        }
        let trash = s.list_trash();
        let get = |id: &str| trash.iter().find(|e| e.id == id).unwrap();
        assert!(get(&f).meta.folder.is_some() && get(&f).title == "夹");
        assert_eq!(
            (
                get(&d).meta.kind,
                get(&d).meta.markdown,
                get(&d).icon.as_deref()
            ),
            (DocKind::Doc, false, Some("🌱"))
        );
        assert_eq!(
            (
                get(&plain).meta.folder.as_deref(),
                get(&plain).icon.as_deref()
            ),
            (None, None)
        );
        assert!(get(&md).meta.markdown);
    }

    /// Deleting many pages (a folder and a selection) writes each index
    /// once, not once a page: every synced write waits for the disk.
    #[test]
    fn delete_many_writes_each_index_once() {
        let lib = Lib::new("delmany");
        let mut s = lib.open();
        let f = s.create_folder("夹", None).unwrap();
        let inside: Vec<String> = (0..10)
            .map(|i| {
                let d = s.create_from(&doc(&format!("里 {i}"))).unwrap();
                s.set_parent(&d, Some(&f)).unwrap();
                d
            })
            .collect();
        let loose: Vec<String> = (0..10)
            .map(|i| s.create_from(&doc(&format!("散 {i}"))).unwrap())
            .collect();
        let _ = s.list();
        let mut items = vec![(f.clone(), None)];
        items.extend(inside.iter().map(|d| (d.clone(), Some(f.clone()))));
        items.extend(loose.iter().map(|d| (d.clone(), None)));
        let journal = s.track_file_changes();
        SYNCED_WRITES.with(|n| n.set(0));
        let (gone, r) = s.delete_many(&items);
        r.unwrap();
        let writes = SYNCED_WRITES.with(|n| n.get());
        // Each shard written once for the index and once for the 回收站, and the local state.
        let shards = items
            .iter()
            .map(|(id, _)| meta::shard_of(id))
            .collect::<HashSet<_>>()
            .len();
        assert!(
            writes <= 2 * shards + 1,
            "{writes} synced writes for {shards} shards"
        );
        assert_eq!(gone.len(), 21);
        assert!(s.list().is_empty());
        assert_eq!(
            s.list_trash().len(),
            11,
            "the folder's pages ride along with it"
        );
        assert_eq!(journal.take().len(), 21, "撤销 sees every page");
        // Opened again: nothing half deleted, and it all comes back.
        let mut s = lib.open();
        assert!(s.list().is_empty());
        assert_eq!(s.list_trash().len(), 11);
        assert!(!s.restore(&f).unwrap());
        assert_eq!(s.list().len(), 11);
    }

    /// One page that cannot go (its name is taken in the 回收站) stays, alone.
    #[test]
    fn delete_many_keeps_only_the_page_that_cannot_go() {
        let lib = Lib::new("delconflict");
        let mut s = lib.open();
        let a = s.create_from(&doc("一")).unwrap();
        let b = s.create_from(&doc("二")).unwrap();
        let c = s.create_from(&doc("三")).unwrap();
        crate::vfs::write(s.trash_dir().join(format!("{b}.xml")), b"x").unwrap();
        let (gone, r) = s.delete_many(&[(a.clone(), None), (b.clone(), None), (c.clone(), None)]);
        r.unwrap();
        assert_eq!(gone, vec![a.clone(), c.clone()]);
        assert_eq!(s.take_warnings().len(), 1);
        assert_eq!(
            s.list().into_iter().map(|e| e.id).collect::<Vec<_>>(),
            vec![b.clone()]
        );
        assert_eq!(
            crate::vfs::read(s.trash_dir().join(format!("{b}.xml"))).unwrap(),
            b"x",
            "never overwritten"
        );
        // Alone, it is an error.
        assert!(s.delete(&b, None).is_err());
        assert!(s.take_warnings().is_empty());
    }

    /// A shard that cannot be re-read (here: made unreadable, which also moves
    /// its change time so the next look re-reads it) must not lose what it
    /// held: refresh dropped the shard's items before reading it back, so one
    /// failed read forgot a just-trashed page for good.
    #[test]
    fn trash_survives_an_unreadable_shard_reread() {
        let lib = Lib::new("trash-unreadable");
        let mut s = lib.open();
        let a = s.create_from(&doc("Umbrella")).unwrap();
        let _b = s.create_from(&doc("Two")).unwrap();
        let _ = s.list();
        let mut w = s.tree_writer();
        let (gone, r) = w.delete_many(&[(a.clone(), None)]);
        r.unwrap();
        assert!(gone.contains(&a));
        let _ = w.list();
        assert!(
            w.list_trash().iter().any(|t| t.id == a),
            "trashed before the shard is made unreadable"
        );
        let shard = lib.dev_file(&device().id, &a);
        #[cfg(unix)]
        let mut guard = PermGuard::new();
        #[cfg(unix)]
        guard.freeze(&shard, 0o000);
        let trash = w.list_trash();
        assert!(
            trash.iter().any(|t| t.id == a),
            "still trashed after the failed re-read: warnings={:?}",
            w.take_warnings()
        );
        #[cfg(unix)]
        guard.thaw();
    }

    /// Names that are names like any other on macOS (`:` is a Finder `/`) stay listed, from
    /// the disk and from the index read back; what leads out of the library never is.
    #[test]
    fn colon_and_backslash_names_stay_listed() {
        for key in [
            "../x.md",
            "a/../x.md",
            "/x.md",
            "a//x.md",
            ".x/y.md",
            "",
            "../",
        ] {
            assert!(!listed(key), "{key:?}");
        }
        #[cfg(windows)]
        for key in ["a\\..\\..\\x.md", "C:x.md", "x.md:s", "C:/"] {
            assert!(!listed(key), "{key:?}");
        }
        #[cfg(not(windows))]
        {
            assert!(listed("2024:11 plan.md") && listed("a\\b/c:d.md") && listed("夹:子/"));
            let lib = Lib::new("colon-names");
            crate::vfs::create_dir_all(lib.0.join("a\\b")).unwrap();
            crate::vfs::write(lib.0.join("2024:11 plan.md"), b"x\n").unwrap();
            crate::vfs::write(lib.0.join("a\\b").join("c.md"), b"y\n").unwrap();
            let rels = |s: &mut Store| s.list().into_iter().map(|e| e.meta.rel).collect::<Vec<_>>();
            let first = rels(&mut lib.open());
            assert!(
                first.contains(&"2024:11 plan.md".into()) && first.contains(&"a\\b/c.md".into()),
                "{first:?}"
            );
            let again = rels(&mut lib.open());
            assert!(
                again.contains(&"2024:11 plan.md".into()) && again.contains(&"a\\b/c.md".into()),
                "read back from the index: {again:?}"
            );
        }
    }

    /// Ids another copy wrote that are not plain names (`../x`, `a/b`, `a.b`) are dropped
    /// from the index and the 回收站, on opening and on a sync refresh, and nothing is
    /// done by them; the entries with proper ids are untouched.
    #[test]
    fn ids_that_are_not_names_are_dropped() {
        for id in [
            "../x", "a/b", "a\\b", "a.b", "..", ".", "", "CON", "x:y", " a", "a\u{0}b",
        ] {
            assert!(!safe_entry_id(id), "{id:?}");
        }
        for id in [
            "3376bc32-b9ee-5acb-85c2-4b0329cab590",
            "far",
            "笔记",
            "ｆｕｌｌ",
            "📘",
        ] {
            assert!(safe_entry_id(id), "{id:?}");
        }
        let t = Trashed {
            meta: Meta::default(),
            deleted: now(),
            root: None,
        };
        let ok = uuid::Uuid::new_v4().to_string();
        let kept = checked_trash(
            [
                ("../../x".to_string(), t.clone()),
                ("a/b".into(), t.clone()),
                (ok.clone(), t.clone()),
            ]
            .into(),
        );
        assert_eq!(kept.keys().collect::<Vec<_>>(), [&ok]);

        let outside = Lib::new("ids-outside");
        crate::vfs::create_dir_all(&outside.0).unwrap();
        crate::vfs::write(outside.0.join("victim.xml"), b"keep").unwrap();
        // From `.delu/library/trash/` up to the temporary folder, then into `outside`.
        let evil = format!(
            "../../../{}/victim",
            outside.0.file_name().unwrap().to_string_lossy()
        );
        let lib = Lib::new("ids");
        let mut a = Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let x = a.create_from(&doc("甲")).unwrap();
        let y = a.create_from(&doc("乙")).unwrap();
        a.delete(&y, None).unwrap();
        crate::vfs::write(lib.0.join("丙.md"), b"c\n").unwrap();
        meta::commit(
            &lib.0,
            &dev("bbbb"),
            &Default::default(),
            vec![
                (evil.clone(), "trashed".into(), meta::trashed_value(&t)),
                ("../丙".into(), "path".into(), "丙.md".into()),
                ("a.b".into(), "path".into(), "丁.md".into()),
            ],
            &mut vec![],
        )
        .unwrap();
        let check = |s: &mut Store| {
            let list = s.list();
            assert!(
                list.iter().any(|e| e.id == x)
                    && list
                        .iter()
                        .any(|e| e.meta.rel == "丙.md" && e.id != "../丙"),
                "{:?}",
                list.iter()
                    .map(|e| (&e.id, &e.meta.rel))
                    .collect::<Vec<_>>()
            );
            assert!(list.iter().all(|e| safe_entry_id(&e.id)));
            assert!(s.trash.contains_key(&y) && !s.trash.contains_key(&evil));
            assert_eq!(
                s.list_trash().into_iter().map(|e| e.id).collect::<Vec<_>>(),
                [y.as_str()]
            );
            assert!(s.restore(&evil).is_err());
            s.purge(&evil).unwrap();
            assert!(outside.0.join("victim.xml").fs_is_file());
        };
        // A sync refresh of the copy already open, and a fresh open.
        check(&mut a);
        check(&mut Store::open_as(lib.0.clone(), &library_key(&lib.0), dev("aaaa")).unwrap());
        assert_eq!(a.load(&x).unwrap().title.text, "甲");
        assert!(!a.restore(&y).unwrap());
    }

    /// 恢复 puts a page back inside the library whatever its record says: a path
    /// elsewhere, a name with separators, or a 回收站 file or folder that is a link.
    #[test]
    fn restoring_stays_in_the_library() {
        let outside = Lib::new("untrash-outside");
        crate::vfs::create_dir_all(&outside.0).unwrap();
        let lib = Lib::new("untrash");
        let mut s = lib.open();
        let root = lib.0.fs_canonicalize().unwrap();
        // A record with a path elsewhere (a 本机文件 never goes to the 回收站).
        let a = s.create_from(&doc("甲")).unwrap();
        s.delete(&a, None).unwrap();
        // (FORMAT 6 keeps no path in a record; older 回收站 indexes and the old layout did.)
        s.trash.get_mut(&a).unwrap().meta.path =
            Some(outside.0.join("planted.xml").to_string_lossy().into_owned());
        s.untrash(&a, None, None).unwrap();
        assert!(!outside.0.join("planted.xml").fs_exists());
        assert!(
            s.file_path(&a)
                .unwrap()
                .fs_canonicalize()
                .unwrap()
                .starts_with(&root)
                && !s.index[&a].local()
        );
        assert!(s.take_warnings().iter().any(|w| w == FROM_OUTSIDE));
        // A name with separators: a name, no more.
        let b = s.create_from(&doc("乙")).unwrap();
        s.delete(&b, None).unwrap();
        s.trash.get_mut(&b).unwrap().meta.rel = "x/..\\..\\..\\乙.xml".into();
        s.untrash(&b, None, None).unwrap();
        let rel = s.index[&b].rel.clone();
        assert!(!rel.contains('/') && !rel.contains('\\'), "{rel}");
        assert!(
            s.file_path(&b)
                .unwrap()
                .fs_canonicalize()
                .unwrap()
                .starts_with(&root)
        );
        #[cfg(unix)]
        {
            // The 回收站 file a link elsewhere: refused, the file left where it is.
            let c = s.create_from(&doc("丙")).unwrap();
            s.delete(&c, None).unwrap();
            let p = s.trash_path(&c);
            crate::vfs::remove_file(&p).unwrap();
            crate::vfs::write(outside.0.join("secret.xml"), docxml::serialize(&doc("秘"))).unwrap();
            std::os::unix::fs::symlink(outside.0.join("secret.xml"), &p).unwrap();
            assert!(s.restore(&c).is_err());
            assert!(outside.0.join("secret.xml").fs_is_file() && p.fs_symlink_metadata().is_ok());
            assert!(s.list().iter().all(|e| e.title != "秘"));
            crate::vfs::remove_file(&p).unwrap();
            // The 回收站 folder a link elsewhere.
            let d = s.create_from(&doc("丁")).unwrap();
            s.delete(&d, None).unwrap();
            let trash = s.internal().join("trash");
            crate::vfs::rename(&trash, outside.0.join("trash")).unwrap();
            std::os::unix::fs::symlink(outside.0.join("trash"), &trash).unwrap();
            assert!(s.restore(&d).is_err());
            assert!(
                outside
                    .0
                    .join("trash")
                    .join(format!("{d}.xml"))
                    .fs_is_file()
            );
        }
    }

    /// A refused file whose bytes are as they were is not read again on the next list: the
    /// refusal carries the same stamp the parse cache uses. Touched, it is read again.
    #[test]
    fn an_unchanged_refused_file_is_read_once() {
        let lib = Lib::new("not-utf8-once");
        crate::vfs::create_dir_all(&lib.0).unwrap();
        let p = lib.0.join("Draft.md");
        crate::vfs::write(&p, [0xff, 0xfe, b'D', 0, b'r', 0]).unwrap();
        let mut s = lib.open();
        DOC_READS.with(|n| n.set(0));
        let _ = s.list();
        assert_eq!(s.not_utf8().len(), 1);
        assert_eq!(DOC_READS.with(|n| n.get()), 1);
        let _ = s.list();
        assert_eq!(
            DOC_READS.with(|n| n.get()),
            1,
            "the same bytes are not read again"
        );
        assert_eq!(s.not_utf8().len(), 1);
        // A new stamp (a byte more) is read again, and still refused.
        crate::vfs::write(&p, [0xff, 0xfe, b'D', 0, b'r', 0, b'a', 0]).unwrap();
        let _ = s.list();
        assert_eq!(DOC_READS.with(|n| n.get()), 2);
        assert_eq!(s.not_utf8().len(), 1);
        // Text again: the refusal goes and the file is listed.
        crate::vfs::write(&p, b"# Draft\n").unwrap();
        let entries = s.list();
        assert!(s.not_utf8().is_empty());
        assert!(entries.iter().any(|e| e.meta.rel == "Draft.md"));
    }

    /// A file added outside the app is read once, on the list that takes it in: no existing
    /// note moved, so the parsed entries stand (by stamp), and the library is not re-read.
    /// (The idle probe's 15k external addition took the whole library's reads with it.)
    #[test]
    fn an_added_file_is_read_once_not_the_library() {
        let lib = Lib::new("added-read-once");
        crate::vfs::create_dir_all(&lib.0).unwrap();
        for name in ["甲.md", "乙.md"] {
            crate::vfs::write(lib.0.join(name), b"# T\n\nText.\n").unwrap();
        }
        let mut s = lib.open();
        let _ = s.list();
        DOC_READS.with(|n| n.set(0));
        crate::vfs::write(lib.0.join("丙.md"), b"# New\n\nAdded outside.\n").unwrap();
        let entries = s.list();
        assert!(entries.iter().any(|e| e.meta.rel == "丙.md"));
        assert_eq!(
            DOC_READS.with(|n| n.get()),
            1,
            "only the added note is read"
        );
        let _ = s.list();
        assert_eq!(DOC_READS.with(|n| n.get()), 1, "and not read again");
    }

    /// A rename outside the app re-reads the renamed note and the notes pointing at it,
    /// not the library: their parsed entries are the only ones a moved path stales.
    #[test]
    fn a_renamed_file_is_read_with_its_embedders_not_the_library() {
        let lib = Lib::new("renamed-read-once");
        crate::vfs::create_dir_all(&lib.0).unwrap();
        crate::vfs::write(lib.0.join("甲.md"), b"# A\n\nText.\n").unwrap();
        crate::vfs::write(lib.0.join("乙.md"), "[B](%E7%94%B2.md)\n".as_bytes()).unwrap();
        crate::vfs::write(lib.0.join("丙.md"), b"# C\n\nOther.\n").unwrap();
        let mut s = lib.open();
        let _ = s.list();
        DOC_READS.with(|n| n.set(0));
        crate::vfs::rename(lib.0.join("甲.md"), lib.0.join("丁.md")).unwrap();
        let entries = s.list();
        assert!(entries.iter().any(|e| e.meta.rel == "丁.md"));
        assert!(entries.iter().any(|e| e.meta.rel == "乙.md"));
        assert_eq!(
            DOC_READS.with(|n| n.get()),
            2,
            "only the renamed note and its embedder are read"
        );
    }

    /// A dangling `[[…]]` and a dangling relative file link resolve the moment their notes
    /// are added outside the app: `linking_pages` matches the raw link text by stem
    /// against the listing as it stands, and the note holding the relative file link is
    /// re-read (its reference points at an added path), so no "unresolved" state strands.
    #[test]
    fn a_dangling_link_resolves_when_its_note_is_added() {
        let (lib, mut s) = lib_with(
            "dangling-added",
            &[
                ("乙.md", "See [[丙]] and [p](future/丁.md).\n"),
                ("戊.md", "Other.\n"),
            ],
        );
        let listed = s.list();
        let b = listed
            .iter()
            .find(|e| e.meta.rel == "乙.md")
            .unwrap()
            .id
            .clone();
        assert_eq!(s.linking_pages("丙", Path::new("")), vec![b.as_str()]);
        DOC_READS.with(|n| n.set(0));
        crate::vfs::write(lib.0.join("丙.md"), "# C\n").unwrap();
        crate::vfs::create_dir_all(lib.0.join("future")).unwrap();
        crate::vfs::write(lib.0.join("future/丁.md"), "# D\n").unwrap();
        let entries = s.list();
        assert!(entries.iter().any(|e| e.meta.rel == "丙.md"));
        assert!(entries.iter().any(|e| e.meta.rel == "future/丁.md"));
        assert_eq!(s.linking_pages("丙", Path::new("")), vec![b.as_str()]);
        let resolved = layout::link_path("", "future/丁.md").unwrap();
        assert!(entries.iter().any(|e| e.meta.rel == resolved));
        assert_eq!(
            DOC_READS.with(|n| n.get()),
            3,
            "only the added notes and the linking note are read"
        );
    }

    /// A write of ours keeps the note's link names until the next listing reads them, and the
    /// stamp changes only when they do.
    #[test]
    fn a_write_keeps_what_the_note_links_to() {
        let first = "See [out](../other/b.md).\n";
        let (_lib, mut s) = lib_with("links-after-write", &[("a.md", first)]);
        let id = id_of(&mut s, "a.md");
        let count = |s: &Store| s.note_links().map(|(_, named)| named.len()).sum::<usize>();
        let stamp = s.links_stamp();
        assert_eq!(count(&s), 1);
        let second = "See [out](../other/b.md). More.\n";
        s.replace_text(&id, second, first).unwrap();
        assert_eq!((count(&s), s.links_stamp()), (1, stamp), "the same links");
        let third = "See [out](../other/b.md) and [[c]].\n";
        s.replace_text(&id, third, second).unwrap();
        assert_eq!(count(&s), 2);
        assert_ne!(s.links_stamp(), stamp);
    }

    /// Links read or written by a copy of the library are news when the copy is taken back, and
    /// never undo a write made here meanwhile.
    #[test]
    fn adopted_links_move_the_stamp_and_never_undo_a_newer_write() {
        let stamp_of = |m: &ParsedMap| (m.stamp, m.names("a").0.join(" "));
        let parsed = |link: &str| Parsed {
            files: vec![link.to_owned()],
            ..Default::default()
        };
        let at = (web_time::SystemTime::UNIX_EPOCH, 1);
        let mut here = ParsedMap::default();

        // read by the copy
        let mut copy = here.copy(None);
        copy.insert("a".into(), at, parsed("one.md"));
        let before = here.stamp;
        here.adopt(&mut copy);
        assert_ne!(here.stamp, before);
        assert_eq!(stamp_of(&here).1, "one.md");

        // written by the copy
        let mut copy = here.copy(Some("a"));
        copy.written("a", (vec!["two.md".into()], Vec::new()));
        let before = here.stamp;
        here.adopt(&mut copy);
        assert_ne!(here.stamp, before);
        assert_eq!(stamp_of(&here).1, "two.md");

        // written here after the copy read it
        let mut copy = here.copy(None);
        copy.insert("a".into(), at, parsed("old.md"));
        here.written("a", (vec!["new.md".into()], Vec::new()));
        let kept = stamp_of(&here);
        here.adopt(&mut copy);
        assert_eq!(stamp_of(&here), kept);

        // read by a copy made after the write: the read stands
        let mut copy = here.copy(None);
        copy.insert("a".into(), at, parsed("read.md"));
        here.adopt(&mut copy);
        assert_eq!(stamp_of(&here).1, "read.md");
    }

    /// A rename that lands on a dangling link's target resolves it the same way, with only
    /// the renamed note re-read (the linking note's raw `[[…]]` text needs no reparse).
    #[test]
    fn a_rename_resolves_a_dangling_link() {
        let (lib, mut s) = lib_with(
            "dangling-renamed-to",
            &[
                ("甲.md", "# A\n"),
                ("乙.md", "See [[丁]].\n"),
                ("丙.md", "Other.\n"),
            ],
        );
        let listed = s.list();
        let b = listed
            .iter()
            .find(|e| e.meta.rel == "乙.md")
            .unwrap()
            .id
            .clone();
        DOC_READS.with(|n| n.set(0));
        crate::vfs::rename(lib.0.join("甲.md"), lib.0.join("丁.md")).unwrap();
        let entries = s.list();
        assert!(entries.iter().any(|e| e.meta.rel == "丁.md"));
        assert_eq!(s.linking_pages("丁", Path::new("")), vec![b.as_str()]);
        assert_eq!(
            DOC_READS.with(|n| n.get()),
            1,
            "only the renamed note is read; the linking note stands"
        );
    }

    /// A rename away from a resolved link makes it dangle: no backlink claims the new name
    /// for the old link, and the linking note (whose file reference pointed at the old
    /// path) is re-read so its parsed entry is formed against the new index.
    #[test]
    fn a_rename_makes_a_resolved_link_dangle() {
        let (lib, mut s) = lib_with(
            "resolved-renamed-away",
            &[
                ("甲.md", "# A\n"),
                ("乙.md", "See [[甲]] and [a](甲.md).\n"),
                ("丙.md", "Other.\n"),
            ],
        );
        let listed = s.list();
        let b = listed
            .iter()
            .find(|e| e.meta.rel == "乙.md")
            .unwrap()
            .id
            .clone();
        assert_eq!(s.linking_pages("甲", Path::new("")), vec![b.as_str()]);
        DOC_READS.with(|n| n.set(0));
        crate::vfs::rename(lib.0.join("甲.md"), lib.0.join("丁.md")).unwrap();
        let entries = s.list();
        assert!(entries.iter().any(|e| e.meta.rel == "丁.md"));
        assert!(!entries.iter().any(|e| e.meta.rel == "甲.md"));
        assert!(s.linking_pages("丁", Path::new("")).is_empty());
        assert_eq!(
            DOC_READS.with(|n| n.get()),
            2,
            "the renamed note and its embedder are read"
        );
    }

    /// The DocxXML form of the same case: a `cite` link's target id is baked at parse
    /// (`links_to_ids`), so when its note is added outside the app the linking page's
    /// entry must be re-read for the link to resolve to the new note's id.
    #[test]
    fn a_dangling_doc_link_resolves_when_its_note_is_added() {
        let lib = Lib::new("dangling-docxml");
        let w = |rel: &str, text: &str| {
            let p = lib.0.join(rel);
            crate::vfs::create_dir_all(p.parent().unwrap()).unwrap();
            crate::vfs::write(p, text).unwrap();
        };
        w(
            "Out.xml",
            "<title>Out</title>\n<p><cite type=\"doc\" href=\"P/B.xml\" file-type=\"docx\">B</cite></p>\n",
        );
        let mut s = lib.open();
        let listed = s.list();
        let out = listed.iter().find(|e| e.meta.rel == "Out.xml").unwrap();
        assert!(
            out.links
                .iter()
                .all(|l| !listed.iter().any(|e| e.id == l.target)),
            "dangling: no link resolves yet: {:?}",
            out.links
        );
        w("P/B.xml", "<title>B</title>\n<p>b</p>\n");
        let entries = s.list();
        let b = entries.iter().find(|e| e.meta.rel == "P/B.xml").unwrap();
        let out = entries.iter().find(|e| e.meta.rel == "Out.xml").unwrap();
        assert!(
            out.links.iter().any(|l| l.target == b.id),
            "resolved to the added note: {:?}",
            out.links
        );
    }

    /// 恢复 into a folder gone from the disk meanwhile: at the top, not an error (#6).
    #[test]
    fn restoring_into_a_folder_gone_lands_at_the_top() {
        let lib = Lib::new("untrash-gone");
        let mut s = lib.open();
        let f = s.create_folder("夹", None).unwrap();
        let a = s.create_from_in(&doc("甲"), Some(&f)).unwrap();
        let b = s.create_from_in(&doc("乙"), Some(&f)).unwrap();
        s.delete(&a, None).unwrap();
        s.delete(&b, None).unwrap();
        crate::vfs::remove_dir_all(lib.0.join("夹")).unwrap();
        // `restore` sees it gone; `untrash` alone, as for a page taken along, too.
        assert!(s.restore(&a).unwrap());
        assert_eq!(s.index[&a].rel, "甲.xml");
        s.untrash(&b, Some(f.clone()), None).unwrap();
        assert_eq!(
            (s.index[&b].rel.as_str(), s.index[&b].parent.as_deref()),
            ("乙.xml", None)
        );
        assert_eq!(s.load(&b).unwrap().title.text, "乙");
    }

    /// A note deleted for good takes its half-typed replies; in the 回收站 they wait.
    #[test]
    fn purge_takes_the_notes_reply_drafts() {
        let lib = Lib::new("purge-drafts");
        let id = "01ARZ3NDEKTSV4RRFFQ69G5FAV";
        crate::vfs::create_dir_all(lib.0.join(".delu/drafts")).unwrap();
        crate::vfs::write(
            lib.0.join("甲.md"),
            format!("---\ndelu-id: {id}\n---\n\nBody words.\n"),
        )
        .unwrap();
        let drafts = lib.0.join(format!(".delu/drafts/{id}.json"));
        crate::vfs::write(&drafts, r#"{"c":"half typed"}"#).unwrap();
        let mut s = lib.open();
        let page = s
            .list()
            .into_iter()
            .find(|e| e.meta.rel == "甲.md")
            .unwrap()
            .id;
        s.delete(&page, None).unwrap();
        assert!(drafts.fs_exists(), "a note in the 回收站 can come back");
        s.purge(&page).unwrap();
        assert!(!drafts.fs_exists(), "gone for good");
    }

    /// A Markdown note with replies half typed for it, at `rel`.
    fn note_with_draft(lib: &Lib, rel: &str, id: &str) {
        let p = lib.0.join(rel);
        crate::vfs::create_dir_all(p.parent().unwrap()).unwrap();
        crate::vfs::write(&p, format!("---\ndelu-id: {id}\n---\n\nWords of {rel}.\n")).unwrap();
        crate::vfs::create_dir_all(lib.0.join(".delu/drafts")).unwrap();
        let draft = lib.0.join(format!(".delu/drafts/{id}.json"));
        crate::vfs::write(draft, r#"{"c":"half typed"}"#).unwrap();
    }

    fn entry_at(s: &mut Store, rel: &str) -> String {
        s.list().into_iter().find(|e| e.meta.rel == rel).unwrap().id
    }

    /// Which of `ids` still have their replies.
    fn drafted<'a>(lib: &Lib, ids: &[&'a str]) -> Vec<&'a str> {
        ids.iter()
            .copied()
            .filter(|id| lib.0.join(format!(".delu/drafts/{id}.json")).fs_exists())
            .collect()
    }

    const INSIDE: &str = "01ARZ3NDEKTSV4RRFFQ69G5FA1";
    const DEEPER: &str = "01ARZ3NDEKTSV4RRFFQ69G5FA2";
    const COPIED_OUT: &str = "01ARZ3NDEKTSV4RRFFQ69G5FA3";
    const COPY_IN_TRASH: &str = "01ARZ3NDEKTSV4RRFFQ69G5FA4";
    const ELSEWHERE: &str = "01ARZ3NDEKTSV4RRFFQ69G5FA5";
    /// Written into F after the last listing: it goes to the 回收站 inside F, with no row of its own.
    const LATE: &str = "01ARZ3NDEKTSV4RRFFQ69G5FA6";
    const ALL: [&str; 6] = [INSIDE, DEEPER, COPIED_OUT, COPY_IN_TRASH, ELSEWHERE, LATE];

    /// A folder F with notes in and under it, two of which have a copy outside (one live, one
    /// in the 回收站 by itself), and a note that was never in it. F is in the 回收站.
    fn a_trashed_folder_of_drafts(name: &str) -> (Lib, Store, String, String) {
        let lib = Lib::new(name);
        note_with_draft(&lib, "F/a.md", INSIDE);
        note_with_draft(&lib, "F/G/b.md", DEEPER);
        note_with_draft(&lib, "F/c.md", COPIED_OUT);
        note_with_draft(&lib, "F/d.md", COPY_IN_TRASH);
        note_with_draft(&lib, "c copy.md", COPIED_OUT);
        note_with_draft(&lib, "d copy.md", COPY_IN_TRASH);
        note_with_draft(&lib, "e.md", ELSEWHERE);
        let mut s = lib.open();
        let copy = entry_at(&mut s, "d copy.md");
        s.delete(&copy, None).unwrap();
        let folder = entry_at(&mut s, "F");
        note_with_draft(&lib, "F/late.md", LATE);
        s.delete(&folder, None).unwrap();
        assert!(
            s.trash_dir().join(&folder).join("late.md").fs_is_file(),
            "setup"
        );
        assert_eq!(
            drafted(&lib, &ALL),
            ALL,
            "a folder in the 回收站 can come back"
        );
        (lib, s, folder, copy)
    }

    /// A folder deleted for good takes the replies of the notes that are gone with it, and
    /// nothing else: a note whose id is still carried keeps them.
    #[test]
    fn purge_of_a_folder_takes_its_notes_reply_drafts() {
        let (lib, mut s, folder, copy) = a_trashed_folder_of_drafts("purge-folder-drafts");
        let log = lib.0.join(format!(".delu/annotations/{INSIDE}.jsonl"));
        crate::vfs::create_dir_all(log.parent().unwrap()).unwrap();
        crate::vfs::write(&log, "kept\n").unwrap();
        let live = crate::vfs::read(lib.0.join("c copy.md")).unwrap();
        s.purge(&folder).unwrap();
        assert_eq!(drafted(&lib, &ALL), [COPIED_OUT, COPY_IN_TRASH, ELSEWHERE]);
        assert!(log.fs_exists(), "only drafts go");
        assert_eq!(crate::vfs::read(lib.0.join("c copy.md")).unwrap(), live);
        s.purge(&copy).unwrap();
        assert_eq!(drafted(&lib, &ALL), [COPIED_OUT, ELSEWHERE]);
    }

    /// 清空回收站, the folder and the copy at once: nothing left carries the copied id.
    #[test]
    fn emptying_the_trash_takes_the_drafts_of_a_folder_and_a_copy_together() {
        let (lib, mut s, folder, copy) = a_trashed_folder_of_drafts("purge-all-drafts");
        s.purge_many(&[folder, copy]).unwrap();
        assert_eq!(drafted(&lib, &ALL), [COPIED_OUT, ELSEWHERE]);
    }

    /// The 自动删除 days take them as 彻底删除 does.
    #[test]
    fn an_expired_folder_takes_its_notes_reply_drafts() {
        let (lib, mut s, folder, _) = a_trashed_folder_of_drafts("expire-folder-drafts");
        let group = s.trash_group(&folder);
        for k in &group {
            s.trash.get_mut(k).unwrap().deleted = 0;
        }
        s.save_trash().unwrap();
        s.list_trash();
        assert_eq!(drafted(&lib, &ALL), [COPIED_OUT, COPY_IN_TRASH, ELSEWHERE]);
    }

    /// A folder whose record has not arrived yet (FORMAT 6) goes with its drafts too.
    #[test]
    fn purge_of_an_unrecorded_folder_takes_its_drafts() {
        let lib = Lib::new("purge-unrecorded-drafts");
        let mut s = lib.open();
        assert!(s.v6);
        let folder = uuid::Uuid::new_v4().to_string();
        let early = s.trash_dir().join(&folder);
        note_with_draft(&lib, "seed.md", INSIDE);
        crate::vfs::create_dir_all(&early).unwrap();
        crate::vfs::rename(lib.0.join("seed.md"), early.join("seed.md")).unwrap();
        s.purge(&folder).unwrap();
        assert!(!early.fs_exists());
        assert_eq!(drafted(&lib, &[INSIDE]), [""; 0]);
    }

    /// 彻底删除 takes a 回收站 file whose record has not arrived yet (FORMAT 6, the
    /// file came first), and never anything by a name that is not an id (#5).
    #[test]
    fn purge_takes_a_file_whose_record_has_not_arrived() {
        let lib = Lib::new("purge-unrecorded");
        let mut s = lib.open();
        assert!(s.v6);
        let id = uuid::Uuid::new_v4().to_string();
        let early = s.trash_dir().join(format!("{id}.md"));
        crate::vfs::write(&early, b"x").unwrap();
        assert!(
            s.list_trash().iter().all(|e| e.id != id),
            "waits for its record"
        );
        s.purge(&id).unwrap();
        assert!(!early.fs_exists());
        // Not an id: nothing goes.
        let outside = Lib::new("purge-outside");
        crate::vfs::create_dir_all(&outside.0).unwrap();
        crate::vfs::write(outside.0.join("victim.xml"), b"keep").unwrap();
        let evil = format!(
            "../../../{}/victim",
            outside.0.file_name().unwrap().to_string_lossy()
        );
        s.purge_many(&[evil, "..".into(), "".into()]).unwrap();
        assert!(outside.0.join("victim.xml").fs_is_file() && s.trash_dir().fs_is_dir());
    }

    /// A move's plan that leads anywhere a move never writes (out of the library, through a
    /// link, the old layout's own files, an unknown entry of `.delu/library/`) removes nothing: it
    /// is kept aside, a warning says so, and the move goes ahead (#2).
    #[test]
    fn a_plan_that_leads_elsewhere_is_set_aside() {
        let outside = Lib::new("plan-outside");
        crate::vfs::create_dir_all(outside.0.join("dir")).unwrap();
        crate::vfs::write(outside.0.join("victim.xml"), b"keep").unwrap();
        let up = format!("../{}", outside.0.file_name().unwrap().to_string_lossy());
        let plans = |id: &str| {
            vec![
                serde_json::json!({ "files": [format!("{up}/victim.xml")], "dirs": [], "internal": [], "assets": false }),
                serde_json::json!({ "files": [], "dirs": [format!("{up}/dir")], "internal": [], "assets": false }),
                serde_json::json!({ "files": ["link/victim.xml"], "dirs": ["link/dir"], "internal": [], "assets": false }),
                serde_json::json!({ "files": [], "dirs": [], "internal": [format!("../{up}")], "assets": false }),
                serde_json::json!({ "files": [], "dirs": [], "internal": ["format.json"], "assets": false }),
                serde_json::json!({ "files": [format!("docs/{id}.xml"), format!("Docs/{id}.xml")], "dirs": [], "internal": [], "assets": false }),
                serde_json::json!({ "files": ["甲.xml"], "dirs": [], "internal": ["trash"], "assets": false, "unknown": 1 }),
            ]
        };
        for n in 0..7 {
            if cfg!(not(unix)) && (n == 2 || n == 6) {
                continue;
            }
            let lib = Lib::new("plan-bad");
            let mut old = Old::new(&lib, 3);
            let a = old.doc("甲", Meta::default());
            old.write();
            let plan = plans(&a).remove(n);
            crate::vfs::create_dir_all(lib.0.join(".delu/library")).unwrap();
            #[cfg(unix)]
            std::os::unix::fs::symlink(&outside.0, lib.0.join("link")).unwrap();
            if n == 6 {
                // `.delu/library/trash` a link elsewhere: a plan naming it is taken (it is one a move
                // writes), and the link goes, not what it leads to.
                #[cfg(unix)]
                std::os::unix::fs::symlink(
                    outside.0.join("dir"),
                    lib.0.join(".delu/library/trash"),
                )
                .unwrap();
                crate::vfs::write(outside.0.join("dir/inside.xml"), b"keep").unwrap();
            }
            crate::vfs::write(
                lib.0.join(".delu/library/migration.json"),
                serde_json::to_vec(&plan).unwrap(),
            )
            .unwrap();
            let mut warnings = vec![];
            migrate::run(&lib.0, &mut warnings)
                .unwrap_or_else(|e| panic!("plan {n} locked the library: {e}"));
            assert!(
                outside.0.join("victim.xml").fs_is_file() && outside.0.join("dir").fs_is_dir(),
                "plan {n}"
            );
            let rejected = lib.0.join(".delu/library/migration.json.rejected");
            if n == 6 {
                assert!(
                    outside.0.join("dir/inside.xml").fs_is_file()
                        && !rejected.fs_exists()
                        && warnings.is_empty(),
                    "{warnings:?}"
                );
            } else {
                assert!(
                    rejected.fs_is_file()
                        && !lib.0.join(".delu/library/migration.json").fs_exists(),
                    "plan {n}"
                );
                assert!(
                    warnings
                        .iter()
                        .any(|w| w.contains("migration.json.rejected")),
                    "plan {n}: {warnings:?}"
                );
            }
            #[cfg(unix)]
            let _ = crate::vfs::remove_file(lib.0.join("link"));
            let mut s = lib.open();
            assert_eq!(
                s.list()
                    .into_iter()
                    .filter(|e| e.meta.folder.is_none())
                    .map(|e| e.title)
                    .collect::<Vec<_>>(),
                ["甲"],
                "plan {n}"
            );
            assert_eq!(s.load(&a).unwrap().title.text, "甲", "plan {n}");
        }
        // At launch the warning reaches the library's warnings.
        let lib = Lib::new("plan-bad-launch");
        let mut old = Old::new(&lib, 3);
        old.doc("甲", Meta::default());
        old.write();
        crate::vfs::create_dir_all(lib.0.join(".delu/library")).unwrap();
        crate::vfs::write(
            lib.0.join(".delu/library/migration.json"),
            serde_json::to_vec(&plans("x").remove(0)).unwrap(),
        )
        .unwrap();
        let mut s = Store::open_library(lib.0.clone()).unwrap();
        assert!(
            s.take_warnings()
                .iter()
                .any(|w| w.contains("migration.json.rejected"))
        );
        assert!(outside.0.join("victim.xml").fs_is_file());
    }

    /// 清空回收站 writes the 回收站's index once.
    #[test]
    fn purge_many_writes_the_trash_index_once() {
        let lib = Lib::new("purgemany");
        let mut s = lib.open();
        let ids: Vec<String> = (0..10)
            .map(|i| s.create_from(&doc(&format!("页 {i}"))).unwrap())
            .collect();
        s.delete_many(&ids.iter().map(|d| (d.clone(), None)).collect::<Vec<_>>())
            .1
            .unwrap();
        assert_eq!(s.list_trash().len(), 10);
        SYNCED_WRITES.with(|n| n.set(0));
        s.purge_many(&ids).unwrap();
        let shards = ids
            .iter()
            .map(|id| meta::shard_of(id))
            .collect::<HashSet<_>>()
            .len();
        assert!(SYNCED_WRITES.with(|n| n.get()) <= shards, "each shard once");
        assert!(s.list_trash().is_empty());
        let left = crate::vfs::read_dir(s.trash_dir())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| !e.file_name().to_string_lossy().starts_with("index.json"))
            .count();
        assert_eq!(left, 0);
        assert!(lib.open().list_trash().is_empty());
    }

    /// The background writer reads back only files that changed.
    #[test]
    fn tree_writer_lists_from_the_parsed_documents() {
        let lib = Lib::new("writerlist");
        let mut s = lib.open();
        let ids: Vec<String> = (0..5)
            .map(|i| s.create_from(&doc(&format!("页 {i}"))).unwrap())
            .collect();
        let _ = s.list();
        let mut w = s.tree_writer();
        DOC_READS.with(|n| n.set(0));
        w.delete(&ids[0], None).unwrap();
        let listed = w.list();
        assert_eq!(listed.len(), 4);
        assert!(listed.iter().all(|e| e.title.starts_with("页")));
        assert_eq!(DOC_READS.with(|n| n.get()), 0);
    }

    /// A first listing off the main thread: counted as it goes, and what it
    /// read is taken over, so the main store reads no document again.
    #[test]
    fn a_listing_elsewhere_is_counted_and_taken_over() {
        let lib = Lib::new("adopt");
        let mut s = lib.open();
        for i in 0..6 {
            s.create_from(&doc(&format!("页 {i}"))).unwrap();
        }
        let mut s = lib.open();
        // Not parsing: listed by their names, nothing read.
        DOC_READS.with(|n| n.set(0));
        assert_eq!(s.list_with(None, false).len(), 6);
        assert_eq!(DOC_READS.with(|n| n.get()), 0);
        let mut w = s.tree_writer();
        let progress = ListProgress::default();
        let listed = w.list_with(Some(&progress), true);
        assert_eq!(
            (
                progress.done.load(std::sync::atomic::Ordering::Relaxed),
                progress.total.load(std::sync::atomic::Ordering::Relaxed)
            ),
            (6, 6)
        );
        assert!(listed.iter().all(|e| e.title.starts_with("页")));
        // Written meanwhile on the main store: still there after taking over.
        let late = s.create_from(&doc("晚到")).unwrap();
        s.adopt(w);
        DOC_READS.with(|n| n.set(0));
        let now = s.list();
        assert_eq!(
            DOC_READS.with(|n| n.get()),
            1,
            "only the page written meanwhile"
        );
        assert_eq!(now.len(), 7);
        assert!(now.iter().any(|e| e.id == late && e.title == "晚到"));
        // What the writer read and wrote stands: placing a page there, the main store reads nothing again.
        let mut w = s.tree_writer();
        let _ = w.list();
        w.move_in_tree(&late, None, None).unwrap();
        let _ = w.list();
        s.adopt(w);
        let before = loads();
        let _ = s.list();
        assert_eq!(loads(), before, "nothing read again");
    }

    #[test]
    fn unreadable_trash_folder_keeps_its_index() {
        let lib = Lib::new("trashdir");
        // FORMAT 5 keeps the 回收站 in `trash/index.json`; 6 keeps its records in the device files.
        STAY_5.with(|k| k.set(true));
        let mut s = lib.open();
        STAY_5.with(|k| k.set(false));
        let a = s.create_from(&doc("一")).unwrap();
        s.delete(&a, None).unwrap();
        // Swap the folder for a file: read_dir fails.
        let trash = lib.0.join(".delu/library/trash");
        let index = crate::vfs::read(trash.join("index.json")).unwrap();
        crate::vfs::rename(&trash, lib.0.join(".delu/library/trash-away")).unwrap();
        crate::vfs::write(&trash, b"").unwrap();
        let mut s = Store {
            file_changes: vec![],
            top_dir: lib.0.clone(),
            index: HashMap::new(),
            foreign: DiskIndex::new(),
            flat: false,
            trash: serde_json::from_slice(&index).unwrap(),
            warnings: vec![],
            loaded: Default::default(),
            opened: Default::default(),
            written: Default::default(),
            titled: Default::default(),
            copied: Default::default(),
            parsed: ParsedMap::default(),
            not_utf8: HashMap::new(),
            not_utf8_list: vec![],
            reserved_ids: HashMap::new(),
            settled_lens: HashMap::new(),
            log_homes: HashMap::new(),
            log_quotes: HashMap::new(),
            evidence: HashMap::new(),
            not_utf8_due: false,
            checked: HashMap::new(),
            written_stamp: std::cell::RefCell::new(HashMap::new()),
            inodes: Default::default(),
            inodes_due: Default::default(),
            writes: Default::default(),
            batch: Default::default(),
            view: Default::default(),
            v5: false,
            me: device(),
            clock: Default::default(),
            seen: Default::default(),
            merged: Default::default(),
            key: library_key(&lib.0),
            place_by_hand: true,
            v6: false,
            seen_trash: Default::default(),
            found: Default::default(),
            purging: Default::default(),
            synced: Default::default(),
            name_later: Default::default(),
            here: Default::default(),
            clean_due: None,
            gates: Default::default(),
            save_job: None,
            ledger: Default::default(),
            relinked: Default::default(),
            rewrites: None,
            relink_turn: Default::default(),
            deferring: false,
            slim: false,
            v4_stars: Default::default(),
        };
        assert_eq!(s.list_trash().len(), 1);
        assert_eq!(s.trash.len(), 1);
    }

    /// Two copies of the app on one library: neither writes back a stale
    /// index over what the other just changed.
    #[test]
    fn two_instances_keep_each_others_entries() {
        let lib = Lib::new("two");
        let mut a = lib.open();
        let mut b = lib.open();
        let one = a.create_from(&doc("一")).unwrap();
        let two = b.create_from(&doc("二")).unwrap();
        a.set_pinned(&one, true).unwrap();
        b.set_width(&two, PageWidth::Wide).unwrap();
        let mut c = lib.open();
        let list = c.list();
        assert_eq!(list.len(), 2);
        assert!(
            list.iter().find(|e| e.id == one).unwrap().meta.pinned,
            "b kept a's entry"
        );
        assert!(
            list.iter().find(|e| e.id == two).unwrap().meta.width == PageWidth::Wide,
            "a kept b's entry"
        );
    }

    #[test]
    fn an_instance_does_not_undo_another_ones_delete() {
        let lib = Lib::new("two-del");
        let mut a = lib.open();
        let mut b = lib.open();
        let id = a.create_from(&doc("一")).unwrap();
        let two = a.create_from(&doc("二")).unwrap();
        a.delete(&id, None).unwrap();
        // `b` still has `id` in memory and changes it: it must not come back.
        b.set_pinned(&id, true).unwrap();
        let mut c = lib.open();
        assert_eq!(
            c.list().iter().map(|e| e.id.as_str()).collect::<Vec<_>>(),
            vec![two.as_str()]
        );
        assert_eq!(c.list_trash().len(), 1);
    }

    #[test]
    fn stale_temporary_path_does_not_block_save() {
        let lib = Lib::new("savefail");
        let mut s = lib.open();
        let id = s.create_from(&doc("旧")).unwrap();
        crate::vfs::create_dir(with_suffix(&s.path(&id), ".tmp")).unwrap();
        s.save(&id, &doc("新")).unwrap();
        assert_eq!(s.load(&id).unwrap().title.text, "新");
    }

    /// A library in the old layout (FORMAT 3 and older), written by hand.
    struct Old<'a> {
        lib: &'a Lib,
        format: u32,
        index: HashMap<String, Meta>,
        trash: HashMap<String, Trashed>,
    }

    impl<'a> Old<'a> {
        fn new(lib: &'a Lib, format: u32) -> Self {
            crate::vfs::create_dir_all(lib.0.join("docs")).unwrap();
            Old {
                lib,
                format,
                index: HashMap::new(),
                trash: HashMap::new(),
            }
        }
        fn put(&mut self, d: &Document, meta: Meta) -> String {
            let id = uuid::Uuid::new_v4().to_string();
            crate::vfs::write(
                self.lib.0.join("docs").join(format!("{id}.xml")),
                docxml::serialize(d),
            )
            .unwrap();
            self.index.insert(
                id.clone(),
                Meta {
                    created: meta.created.max(1),
                    modified: 1,
                    ..meta
                },
            );
            id
        }
        fn doc(&mut self, title: &str, meta: Meta) -> String {
            self.put(&doc(title), meta)
        }
        fn raw(&mut self, xml: &str, meta: Meta) -> String {
            let id = uuid::Uuid::new_v4().to_string();
            crate::vfs::write(self.lib.0.join("docs").join(format!("{id}.xml")), xml).unwrap();
            self.index.insert(
                id.clone(),
                Meta {
                    created: 1,
                    modified: 1,
                    ..meta
                },
            );
            id
        }
        fn md(&mut self, name: &str, body: &str, meta: Meta) -> String {
            let id = uuid::Uuid::new_v4().to_string();
            crate::vfs::write(self.lib.0.join("docs").join(format!("{id}.md")), body).unwrap();
            self.index.insert(
                id.clone(),
                Meta {
                    created: 1,
                    modified: 1,
                    markdown: true,
                    name: Some(name.into()),
                    ..meta
                },
            );
            id
        }
        fn folder(&mut self, name: &str, parent: Option<&str>) -> String {
            let id = uuid::Uuid::new_v4().to_string();
            self.index.insert(
                id.clone(),
                Meta {
                    folder: Some(name.into()),
                    parent: parent.map(str::to_string),
                    created: 1,
                    modified: 1,
                    ..Default::default()
                },
            );
            id
        }
        fn trashed(&mut self, title: &str) -> String {
            let id = uuid::Uuid::new_v4().to_string();
            crate::vfs::create_dir_all(self.lib.0.join("trash")).unwrap();
            crate::vfs::write(
                self.lib.0.join("trash").join(format!("{id}.xml")),
                docxml::serialize(&doc(title)),
            )
            .unwrap();
            self.trash.insert(
                id.clone(),
                Trashed {
                    meta: Meta {
                        created: 1,
                        modified: 1,
                        ..Default::default()
                    },
                    deleted: now(),
                    root: None,
                },
            );
            id
        }
        fn write(&self) {
            crate::vfs::write(
                self.lib.0.join("index.json"),
                serde_json::to_vec(&self.index).unwrap(),
            )
            .unwrap();
            crate::vfs::create_dir_all(self.lib.0.join("trash")).unwrap();
            crate::vfs::write(
                self.lib.0.join("trash/index.json"),
                serde_json::to_vec(&self.trash).unwrap(),
            )
            .unwrap();
            crate::vfs::write(
                self.lib.0.join("format.json"),
                format!("{{\"format\": {}}}", self.format),
            )
            .unwrap();
        }
    }

    /// `doc` with a paragraph mentioning each of `targets`.
    fn linking(title: &str, targets: &[(&str, &str)]) -> Document {
        let mut d = doc(title);
        for (id, t) in targets {
            let mut text = crate::model::RichText::plain("见 ");
            text.push(
                "\u{fffc}",
                crate::model::Marks {
                    inline: Some(docxml::to_inline(crate::model::InlineKind::DocLink(
                        crate::model::InlineDocLink {
                            id: id.to_string(),
                            title: t.to_string(),
                        },
                    ))),
                    ..Default::default()
                },
            );
            let mut b = crate::model::Block::text("");
            b.text = text;
            d.blocks.push(b);
        }
        d
    }

    /// The names of the folders `id` is in, outermost first.
    fn folders_of(list: &[Entry], id: &str) -> Vec<String> {
        let by: HashMap<&str, &Entry> = list.iter().map(|e| (e.id.as_str(), e)).collect();
        let mut out = vec![];
        let mut p = by[id].meta.parent.as_deref();
        while let Some(f) = p {
            out.insert(0, by[f].title.clone());
            p = by[f].meta.parent.as_deref();
        }
        out
    }

    fn targets(e: &Entry) -> Vec<String> {
        let mut t: Vec<String> = e.links.iter().map(|l| l.target.clone()).collect();
        t.sort();
        t
    }

    /// FORMAT 3 → 4: every document keeps its id, text, folder and links;
    /// files are named by title (clashes numbered, illegal characters
    /// replaced), links become relative paths, Markdown stays Markdown,
    /// 本机文件 stay where they are, the 回收站 and the app's own files move
    /// into `.delu/library/`, and the old layout is kept whole as a backup.
    #[test]
    fn format_3_moves_to_real_folders() {
        let lib = Lib::new("to-folders");
        let outside = Lib::new("to-folders-outside");
        crate::vfs::create_dir_all(&outside.0).unwrap();
        crate::vfs::write(outside.0.join("外面.md"), "外面的笔记\n").unwrap();
        let mut old = Old::new(&lib, 3);
        let work = old.folder("工作", None);
        let sub = old.folder("子", Some(&work));
        let deep = old.folder("深", Some(&sub));
        let same1 = old.folder("同名", None);
        let same2 = old.folder("同名", None);
        old.index.get_mut(&same2).unwrap().created = 2;
        let slash = old.folder("a/b", None);
        let lost = old.folder("孤儿", Some("no-such-folder"));
        let w1 = old.doc(
            "周报",
            Meta {
                parent: Some(work.clone()),
                created: 10,
                pinned: true,
                opened: 77,
                ..Default::default()
            },
        );
        let w2 = old.doc(
            "周报",
            Meta {
                parent: Some(work.clone()),
                created: 20,
                ..Default::default()
            },
        );
        let top = old.doc(
            "周报",
            Meta {
                created: 30,
                ..Default::default()
            },
        );
        let odd = old.doc(
            "x:y?<z>",
            Meta {
                parent: Some(sub.clone()),
                ..Default::default()
            },
        );
        let empty = old.doc(
            "",
            Meta {
                parent: Some(slash.clone()),
                ..Default::default()
            },
        );
        let con = old.doc("CON", Meta::default());
        let dot = old.doc(
            ".hidden",
            Meta {
                parent: Some(lost.clone()),
                ..Default::default()
            },
        );
        let md = old.md(
            "随手记",
            "看图 ![](assets/p.png)\n",
            Meta {
                parent: Some(deep.clone()),
                ..Default::default()
            },
        );
        let index_doc = old.put(
            &linking(
                "索引",
                &[(&w1, "周报"), (&md, "随手记"), ("gone-id", "已删除")],
            ),
            Meta::default(),
        );
        let back = old.put(
            &linking("回链", &[(&index_doc, "索引"), (&w2, "周报")]),
            Meta {
                parent: Some(deep.clone()),
                ..Default::default()
            },
        );
        let pic = old.raw(
            "<title>图</title>\n<img src=\"assets/p.png\"/>\n<p>=\"assets/x\"</p>\n",
            Meta {
                parent: Some(same2.clone()),
                ..Default::default()
            },
        );
        let local = uuid::Uuid::new_v4().to_string();
        let local_file = outside.0.fs_canonicalize().unwrap().join("外面.md");
        old.index.insert(
            local.clone(),
            Meta {
                created: 1,
                modified: 1,
                markdown: true,
                path: Some(local_file.to_string_lossy().into()),
                opened: 5,
                ..Default::default()
            },
        );
        // An entry whose file is gone is dropped.
        old.index.insert(
            uuid::Uuid::new_v4().to_string(),
            Meta {
                created: 1,
                modified: 1,
                ..Default::default()
            },
        );
        let trashed = old.trashed("删掉的");
        // Another computer's 本机文件: asked before moving.
        let away = uuid::Uuid::new_v4().to_string();
        old.index.insert(
            away.clone(),
            Meta {
                created: 1,
                modified: 1,
                markdown: true,
                path: Some("/no/such/notes.md".into()),
                ..Default::default()
            },
        );
        old.write();
        crate::vfs::create_dir_all(lib.0.join("assets")).unwrap();
        crate::vfs::write(lib.0.join("assets/p.png"), b"png").unwrap();
        crate::vfs::create_dir_all(lib.0.join("themes")).unwrap();
        crate::vfs::write(lib.0.join("themes/mine.json"), b"{}").unwrap();
        crate::vfs::write(lib.0.join("preferences.json"), b"{\"a\":1}").unwrap();
        crate::vfs::write(
            lib.0.join("settings.json"),
            b"{\"window_size\":[800.0,600.0],\"sidebar_width\":250.0}",
        )
        .unwrap();
        // What the old layout says, to compare with.
        let before: HashMap<String, (String, String)> = crate::vfs::read_dir(lib.0.join("docs"))
            .unwrap()
            .flatten()
            .map(|e| {
                let p = e.path();
                let id = p.file_stem().unwrap().to_string_lossy().into_owned();
                let text = crate::vfs::read_to_string(&p).unwrap();
                let d = if p.extension().unwrap() == "md" {
                    crate::markdown::parse_file(&text, "", None)
                } else {
                    docxml::parse(&text).unwrap()
                };
                (id, (d.title.text.clone(), d.plain_text()))
            })
            .collect();

        assert_eq!(
            Store::migration_state(&lib.0),
            MigrationState::NeedsConsent(ConsentReason::OtherDevice(DeviceHint::MissingFile(
                "/no/such/notes.md".into()
            )))
        );
        old.index.retain(|k, _| k != &away);
        old.write();
        assert_eq!(Store::migration_state(&lib.0), MigrationState::Silent);
        let report = Store::migrate(&lib.0).unwrap();
        assert_eq!((report.docs, report.folders), (before.len(), 7));
        assert_eq!(
            report.backup,
            lib.0.join(".delu/library").join(migrate::BACKUP)
        );
        assert_eq!(Store::migration_state(&lib.0), MigrationState::NotNeeded);
        let mut s = lib.open();
        let list = s.list();
        assert!(s.warnings.is_empty(), "{:?}", s.warnings);
        let by: HashMap<&str, &Entry> = list.iter().map(|e| (e.id.as_str(), e)).collect();
        // Text and titles.
        for (id, (title, body)) in &before {
            let d = s.load(id).unwrap();
            assert_eq!(
                d.plain_text(),
                body.replace("](assets/", "](.assets/"),
                "{title}"
            );
            if id != &md {
                assert_eq!(d.title.text, *title);
            }
        }
        assert_eq!(by[md.as_str()].title, "随手记");
        // Folders.
        assert_eq!(folders_of(&list, &w1), ["工作"]);
        assert_eq!(folders_of(&list, &odd), ["工作", "子"]);
        assert_eq!(folders_of(&list, &md), ["工作", "子", "深"]);
        assert_eq!(folders_of(&list, &back), ["工作", "子", "深"]);
        assert_eq!(folders_of(&list, &empty), ["a／b"]);
        assert_eq!(folders_of(&list, &dot), ["孤儿"]);
        assert_eq!(folders_of(&list, &pic), ["同名 (2)"]);
        assert!(folders_of(&list, &top).is_empty() && folders_of(&list, &con).is_empty());
        assert_eq!(by[same1.as_str()].title, "同名");
        // Files named by title.
        for (id, rel) in [
            (&w1, "工作/周报.xml"),
            (&w2, "工作/周报 (2).xml"),
            (&top, "周报.xml"),
            (&odd, "工作/子/x：y？＜z＞.xml"),
            (&empty, "a／b/Untitled.xml"),
            (&con, "CON_.xml"),
            (&dot, "孤儿/hidden.xml"),
            (&md, "工作/子/深/随手记.md"),
            (&index_doc, "索引.xml"),
            (&back, "工作/子/深/回链.xml"),
            (&pic, "同名 (2)/图.xml"),
        ] {
            assert_eq!(s.file_path(id).unwrap(), s.abs(rel), "{rel}");
            assert!(s.abs(rel).fs_is_file(), "{rel}");
        }
        // Links: the same targets, written as relative paths.
        assert_eq!(targets(by[index_doc.as_str()]), {
            let mut t = vec![w1.clone(), md.clone(), "gone-id".into()];
            t.sort();
            t
        });
        assert_eq!(targets(by[back.as_str()]), {
            let mut t = vec![index_doc.clone(), w2.clone()];
            t.sort();
            t
        });
        let text = crate::vfs::read_to_string(s.abs("索引.xml")).unwrap();
        assert!(
            text.contains("href=\"工作/周报.xml\"")
                && text.contains("href=\"工作/子/深/随手记.md\"")
                && text.contains("doc-id=\"gone-id\""),
            "{text}"
        );
        let text = crate::vfs::read_to_string(s.abs("工作/子/深/回链.xml")).unwrap();
        assert!(
            text.contains("href=\"../../../索引.xml\"")
                && text.contains("href=\"../../周报 (2).xml\""),
            "{text}"
        );
        // No id is written in any document.
        for id in before.keys() {
            for e in &list {
                if let Some(p) = s.file_path(&e.id)
                    && !e.meta.local()
                {
                    assert!(!crate::vfs::read_to_string(p).unwrap().contains(id.as_str()));
                }
            }
        }
        // Images: `.assets/`, the sources with them.
        assert!(lib.0.join(".assets/p.png").fs_is_file() && !lib.0.join("assets").fs_exists());
        assert_eq!(
            crate::vfs::read_to_string(s.abs("同名 (2)/图.xml")).unwrap(),
            "<title>图</title>\n<img src=\".assets/p.png\"/>\n<p>=\"assets/x\"</p>\n"
        );
        assert_eq!(
            crate::vfs::read_to_string(s.abs("工作/子/深/随手记.md")).unwrap(),
            "看图 ![](.assets/p.png)\n"
        );
        // Attached and local information.
        assert!(by[w1.as_str()].meta.pinned);
        assert_eq!(by[w1.as_str()].meta.opened, 77);
        let index = lib.meta_text();
        assert!(
            !index.contains("opened") && !index.contains("外面") && index.contains("\"工作/子/\"")
        );
        assert!(by[local.as_str()].meta.local());
        assert_eq!(s.load(&local).unwrap().plain_text(), "外面的笔记");
        assert!(local_file.fs_is_file());
        assert_eq!(s.settings().window_size, Some([800., 600.]));
        assert_eq!(s.settings().sidebar_width, Some(250.));
        assert!(
            lib.0.join(".delu/library/preferences.json").fs_is_file()
                && lib.0.join(".delu/library/themes/mine.json").fs_is_file()
        );
        // What the user sees: their folders and notes only.
        let mut top_names: Vec<String> = crate::vfs::read_dir(&lib.0)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        top_names.sort();
        assert_eq!(
            top_names,
            [
                ".assets",
                ".delu",
                "CON_.xml",
                "a／b",
                "同名",
                "同名 (2)",
                "周报.xml",
                "孤儿",
                "工作",
                "索引.xml"
            ]
        );
        // The old layout, whole, as a backup.
        let backup = lib.0.join(".delu/library").join(migrate::BACKUP);
        for id in before.keys() {
            assert!(
                backup.join("docs").join(format!("{id}.xml")).fs_is_file()
                    || backup.join("docs").join(format!("{id}.md")).fs_is_file()
            );
        }
        assert!(
            backup.join("index.json").fs_is_file()
                && backup.join("format.json").fs_is_file()
                && backup.join("trash/index.json").fs_is_file()
        );
        // The 回收站 came along.
        let t = s.list_trash();
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].title, "删掉的");
        drop(s);
        // Reopening changes nothing.
        let mut s = lib.open();
        let again = s.list();
        assert!(s.warnings.is_empty(), "{:?}", s.warnings);
        assert_eq!(
            {
                let mut a: Vec<_> = again
                    .iter()
                    .map(|e| (e.id.clone(), e.title.clone(), e.meta.parent.clone()))
                    .collect();
                a.sort();
                a
            },
            {
                let mut a: Vec<_> = list
                    .iter()
                    .map(|e| (e.id.clone(), e.title.clone(), e.meta.parent.clone()))
                    .collect();
                a.sort();
                a
            }
        );
        // Saving what was loaded writes the same bytes: the new layout round-trips.
        for e in again.iter().filter(|e| e.meta.folder.is_none()) {
            let p = s.file_path(&e.id).unwrap();
            let bytes = crate::vfs::read(&p).unwrap();
            let d = s.load_for_edit(&e.id, false).unwrap();
            s.save(&e.id, &d).unwrap();
            assert_eq!(s.file_path(&e.id).unwrap(), p, "{}", e.title);
            // (图 was written by hand, not in the canonical form: stable from its first save.)
            if e.id == pic {
                let d = s.load_for_edit(&e.id, false).unwrap();
                let once = crate::vfs::read(&p).unwrap();
                s.save(&e.id, &d).unwrap();
                assert_eq!(crate::vfs::read(&p).unwrap(), once);
                continue;
            }
            assert_eq!(crate::vfs::read(&p).unwrap(), bytes, "{}", e.title);
        }
        s.restore(&trashed).unwrap();
        assert_eq!(s.file_path(&trashed).unwrap(), s.abs("删掉的.xml"));
    }

    /// A move that fails half way leaves the old library exactly as it was;
    /// one interrupted by a crash is undone on the next launch, then done.
    #[test]
    fn failed_migration_leaves_the_old_library() {
        let lib = Lib::new("fail-migration");
        let mut old = Old::new(&lib, 3);
        let f = old.folder("夹", None);
        for i in 0..4 {
            old.doc(
                &format!("文{i}"),
                Meta {
                    parent: Some(f.clone()),
                    ..Default::default()
                },
            );
        }
        old.write();
        crate::vfs::create_dir_all(lib.0.join("assets")).unwrap();
        let snapshot = |root: &Path| {
            let mut v = vec![];
            fn walk(d: &Path, v: &mut Vec<(PathBuf, Vec<u8>)>) {
                for e in crate::vfs::read_dir(d).unwrap().flatten() {
                    let p = e.path();
                    if p.fs_is_dir() {
                        v.push((p.clone(), vec![]));
                        walk(&p, v);
                    } else {
                        v.push((p.clone(), crate::vfs::read(&p).unwrap()));
                    }
                }
            }
            walk(root, &mut v);
            v.sort();
            v
        };
        let before: Vec<_> = snapshot(&lib.0)
            .into_iter()
            .filter(|(p, _)| !p.starts_with(lib.0.join(".delu")) && !p.ends_with(".lock"))
            .collect();
        let err = Store::migrate(&lib.0).expect_err("the injected failure");
        assert!(err.to_string().contains("is unchanged"), "{err}");
        let after: Vec<_> = snapshot(&lib.0)
            .into_iter()
            .filter(|(p, _)| !p.starts_with(lib.0.join(".delu")) && !p.ends_with(".lock"))
            .collect();
        assert_eq!(after, before);
        assert!(
            !lib.0.join(".delu/library/format.json").fs_exists()
                && !lib.0.join(".delu/library/index.json").fs_exists()
        );
        // It still opens and works, in the old layout.
        let mut s = lib.open();
        assert_eq!(s.list().len(), 5);
        assert!(!s.create_from(&doc("还能写")).unwrap().is_empty());
        drop(s);

        // A crash: the plan and some of what it wrote are there.
        let crashed = Lib::new("crashed");
        let mut old = Old::new(&crashed, 3);
        let a = old.doc("甲", Meta::default());
        old.write();
        crate::vfs::create_dir_all(crashed.0.join(".delu/library")).unwrap();
        crate::vfs::create_dir_all(crashed.0.join("半路")).unwrap();
        crate::vfs::write(crashed.0.join("甲.xml"), b"half").unwrap();
        crate::vfs::write(crashed.0.join(".delu/library/migration.json"), b"{\"files\":[\"\xe7\x94\xb2.xml\"],\"dirs\":[\"\xe5\x8d\x8a\xe8\xb7\xaf\"],\"internal\":[],\"assets\":false}").unwrap();
        let mut s = crashed.migrated();
        assert!(!crashed.0.join("半路").fs_exists());
        assert_eq!(s.load(&a).unwrap().title.text, "甲");
        assert_eq!(s.file_path(&a).unwrap(), s.abs("甲.xml"));
        assert_eq!(s.list().len(), 1);
        // Committed but not cleaned up: the old layout is set aside on open.
        crate::vfs::write(crashed.0.join("format.json"), b"{\"format\": 3}").unwrap();
        crate::vfs::create_dir_all(crashed.0.join("docs")).unwrap();
        drop(s);
        let mut s = crashed.open();
        assert!(!crashed.0.join("format.json").fs_exists() && !crashed.0.join("docs").fs_exists());
        assert!(
            crashed
                .0
                .join(".delu/library")
                .join(migrate::BACKUP)
                .join("format.json.2")
                .fs_is_file()
        );
        assert_eq!(s.list().len(), 1);
    }

    /// Moving and renaming change the files, and the links pointing at them
    /// (and out of them) follow; an open editor's baseline follows too.
    #[test]
    fn moves_and_renames_keep_links() {
        let lib = Lib::new("relink");
        let mut s = lib.open();
        let a = s.create_from(&doc("甲")).unwrap();
        let b = s.create_from(&linking("乙", &[(&a, "甲")])).unwrap();
        let a_doc = linking("甲", &[(&b, "乙")]);
        s.save(&a, &a_doc).unwrap();
        assert!(
            crate::vfs::read_to_string(s.abs("甲.xml"))
                .unwrap()
                .contains("href=\"乙.xml\"")
        );
        s.load_for_edit(&a, false).unwrap();
        let f = s.create_folder("夹", None).unwrap();
        assert!(lib.0.join("夹").fs_is_dir());
        s.set_parent(&b, Some(&f)).unwrap();
        assert!(s.abs("夹/乙.xml").fs_is_file() && !s.abs("乙.xml").fs_exists());
        assert!(
            crate::vfs::read_to_string(s.abs("甲.xml"))
                .unwrap()
                .contains("href=\"夹/乙.xml\"")
        );
        assert!(
            crate::vfs::read_to_string(s.abs("夹/乙.xml"))
                .unwrap()
                .contains("href=\"../甲.xml\"")
        );
        // The open editor of 甲 saves without a conflict.
        s.save(&a, &a_doc).unwrap();
        s.rename(&f, "新夹").unwrap();
        assert!(
            crate::vfs::read_to_string(s.abs("甲.xml"))
                .unwrap()
                .contains("href=\"新夹/乙.xml\"")
        );
        // A title typed in the editor renames the file; a taken name is numbered.
        s.save(&a, &linking("丙", &[(&b, "乙")])).unwrap();
        assert!(s.abs("丙.xml").fs_is_file() && !s.abs("甲.xml").fs_exists());
        assert!(
            crate::vfs::read_to_string(s.abs("新夹/乙.xml"))
                .unwrap()
                .contains("href=\"../丙.xml\"")
        );
        let c = s.create_from(&doc("丙")).unwrap();
        assert_eq!(s.file_path(&c).unwrap(), s.abs("丙 (2).xml"));
        s.save(&c, &doc("丙")).unwrap();
        assert_eq!(
            s.file_path(&c).unwrap(),
            s.abs("丙 (2).xml"),
            "a numbered name fits its title"
        );
        let list = s.list();
        assert_eq!(
            targets(list.iter().find(|e| e.id == b).unwrap()),
            std::slice::from_ref(&a)
        );
        // Undo of the move puts the file back, links too.
        let journal = s.track_file_changes();
        s.set_parent(&b, None).unwrap();
        let changes = journal.take();
        assert!(s.abs("乙.xml").fs_is_file());
        s.apply_file_history(&changes, false).unwrap();
        assert!(s.abs("新夹/乙.xml").fs_is_file() && !s.abs("乙.xml").fs_exists());
        assert!(
            crate::vfs::read_to_string(s.abs("丙.xml"))
                .unwrap()
                .contains("href=\"新夹/乙.xml\"")
        );
    }

    /// #471: an `@` mention in a Markdown page is a link to the page or folder,
    /// relative to the file, so it comes back from disk as a link, not as its title alone.
    #[test]
    fn markdown_mentions_stay_links() {
        let lib = Lib::new("md-mention");
        let mut s = lib.open();
        let f = s.create_folder("命令 集", None).unwrap();
        let g = s.create_folder("Bash", None).unwrap();
        let a = s.create_from_in(&doc("甲 乙"), Some(&f)).unwrap();
        let m = s.create_markdown_in(&doc("笔记"), "", Some(&g)).unwrap();
        s.save(
            &m,
            &linking(
                "笔记",
                &[(&f, "命令 集"), (&a, "甲 乙"), ("no-such-id", "别处")],
            ),
        )
        .unwrap();
        let text = crate::vfs::read_to_string(s.file_path(&m).unwrap()).unwrap();
        assert!(
            text.contains("见 [命令 集](../命令%20集/)")
                && text.contains("见 [甲 乙](../命令%20集/甲%20乙.xml)"),
            "{text}"
        );
        assert!(
            text.contains("见 别处\n") || text.ends_with("见 别处\n"),
            "a mention of nothing keeps its title: {text}"
        );
        let back = s.load(&m).unwrap();
        let links: Vec<Option<String>> = back
            .blocks
            .iter()
            .flat_map(|b| b.text.spans().map(|(_, k)| k.link.clone()))
            .flatten()
            .map(Some)
            .collect();
        assert_eq!(
            links,
            [
                Some("../命令%20集/".to_string()),
                Some("../命令%20集/甲%20乙.xml".to_string())
            ]
        );
    }

    /// A Markdown file made by another program, listed: its id.
    fn md_file(s: &mut Store, name: &str, text: &str) -> String {
        crate::vfs::write(s.abs(name), text).unwrap();
        s.list();
        s.ids_at(name).pop().unwrap()
    }

    /// One editor save with `title` in the title field; a rename it owes is followed, as the app does.
    fn save_title(s: &mut Store, id: &str, d: &mut Document, was: &str, title: &str, typing: bool) {
        d.title = crate::model::RichText::plain(title);
        let (_, due) = s.save_editor_titled(id, d, was, typing).unwrap();
        assert!(!(due && typing), "a title being typed moves nothing");
        if due {
            s.follow_name(id, title).unwrap();
        }
    }

    fn name_of(s: &Store, id: &str) -> String {
        let p = s.file_path(id).unwrap();
        assert!(p.fs_is_file(), "{}", p.display());
        p.file_name().unwrap().to_string_lossy().into_owned()
    }

    /// CONSTITUTION Article 7: typing a title and taking it out again leaves the file's name.
    #[test]
    fn a_title_being_typed_renames_nothing_and_is_kept() {
        let lib = Lib::new("title-typed");
        let mut s = lib.open();
        let a = md_file(&mut s, "One two three.md", "Body.\n");
        let mut d = s.load_for_edit(&a, false).unwrap();
        let was = d.title.text.clone();
        for typed in ["T", "Trash", "Tras", "T"] {
            save_title(&mut s, &a, &mut d, &was, typed, true);
            assert_eq!(name_of(&s, &a), "One two three.md");
            assert_eq!(s.title_draft(&a).as_deref(), Some(typed));
        }
        // An app ended here still has the letters.
        assert_eq!(lib.open().title_draft(&a).as_deref(), Some("T"));
        for typing in [true, false] {
            save_title(&mut s, &a, &mut d, &was, "", typing);
            assert_eq!(name_of(&s, &a), "One two three.md");
            assert_eq!(s.title_draft(&a), None);
        }
        let text = crate::vfs::read_to_string(s.file_path(&a).unwrap()).unwrap();
        assert_eq!(text, "Body.\n", "no front matter is left behind");
    }

    /// The case found on a phone: a note with no title of its own, a word typed into the empty
    /// title and taken out again.
    #[test]
    fn a_note_with_no_title_typed_in_and_emptied_keeps_its_name() {
        let lib = Lib::new("title-none");
        let mut s = lib.open();
        let a = md_file(&mut s, "Untitled.md", "One two three\n");
        let mut d = s.load_for_edit(&a, false).unwrap();
        assert_eq!(d.title.text, "");
        for typed in ["T", "Trash", "Tr", "T", ""] {
            save_title(&mut s, &a, &mut d, "", typed, true);
            assert_eq!(name_of(&s, &a), "Untitled.md");
        }
        save_title(&mut s, &a, &mut d, "", "", false);
        assert_eq!(name_of(&s, &a), "Untitled.md");
        let text = crate::vfs::read_to_string(s.file_path(&a).unwrap()).unwrap();
        assert_eq!(text, "One two three\n");
    }

    /// A title half typed in the editor when the app was ended, then a name chosen in the list:
    /// opening the note again shows the chosen one.
    #[test]
    fn a_rename_from_the_list_leaves_no_half_typed_title() {
        let lib = Lib::new("title-renamed");
        let mut s = lib.open();
        let a = md_file(&mut s, "Plan.md", "Body.\n");
        let mut d = s.load_for_edit(&a, false).unwrap();
        save_title(&mut s, &a, &mut d, "Plan", "Rep", true);
        let mut s = lib.open();
        s.rename(&a, "Budget").unwrap();
        let s = lib.open();
        assert_eq!(name_of(&s, &a), "Budget.md");
        // as the app fills the title on open: the letters kept for it, else the note's own
        let shown = s
            .title_draft(&a)
            .unwrap_or_else(|| s.load(&a).unwrap().title.text);
        assert_eq!(shown, "Budget");
    }

    /// The person done with the title: one rename, the links with it, nothing more on later saves.
    #[test]
    fn a_finished_title_renames_once_and_links_follow() {
        let lib = Lib::new("title-done");
        let mut s = lib.open();
        let a = md_file(&mut s, "Plan.md", "Body.\n");
        let b = md_file(&mut s, "Home.md", "See [[Plan]].\n");
        let mut d = s.load_for_edit(&a, false).unwrap();
        for typed in ["R", "Rep"] {
            save_title(&mut s, &a, &mut d, "Plan", typed, true);
        }
        let home = |s: &Store| crate::vfs::read_to_string(s.file_path(&b).unwrap()).unwrap();
        assert_eq!(home(&s), "See [[Plan]].\n");
        save_title(&mut s, &a, &mut d, "Plan", "Report", false);
        assert_eq!(name_of(&s, &a), "Report.md");
        assert_eq!(home(&s), "See [[Report]].\n");
        assert!(!s.abs("Plan.md").fs_exists() && !s.abs("R.md").fs_exists());
        assert_eq!(s.title_draft(&a), None);
        save_title(&mut s, &a, &mut d, "Report", "Report", false);
        assert_eq!(name_of(&s, &a), "Report.md");
    }

    /// A rename made outside the app stands, unless the person changed the title: then their one
    /// rename goes from the new name.
    #[test]
    fn a_rename_made_outside_is_not_undone_by_a_save() {
        let lib = Lib::new("title-outside");
        let mut s = lib.open();
        let a = md_file(&mut s, "Plan.md", "Body.\n");
        let mut d = s.load_for_edit(&a, false).unwrap();
        crate::vfs::rename(s.abs("Plan.md"), s.abs("Moved.md")).unwrap();
        s.list();
        d.blocks[0].text = crate::model::RichText::plain("Body, more.");
        for typing in [true, false] {
            save_title(&mut s, &a, &mut d, "Plan", "Plan", typing);
            assert_eq!(name_of(&s, &a), "Moved.md");
            assert!(!s.abs("Plan.md").fs_exists());
        }
        assert_eq!(s.file_title(&a).unwrap(), "Moved");
        save_title(&mut s, &a, &mut d, "Plan", "Mine", true);
        assert_eq!(name_of(&s, &a), "Moved.md");
        save_title(&mut s, &a, &mut d, "Plan", "Mine", false);
        assert_eq!(name_of(&s, &a), "Mine.md");
        assert!(!s.abs("Moved.md").fs_exists());
    }

    /// Two notes with one title: the second is numbered, and keeps that name when saved later, also
    /// once the plain name is free.
    #[test]
    fn a_taken_name_is_numbered_once() {
        let lib = Lib::new("title-taken");
        let mut s = lib.open();
        let a = md_file(&mut s, "Plan.md", "First.\n");
        let b = md_file(&mut s, "Draft.md", "Second.\n");
        let mut d = s.load_for_edit(&b, false).unwrap();
        save_title(&mut s, &b, &mut d, "Draft", "Plan", false);
        assert_eq!(name_of(&s, &b), "Plan (2).md");
        assert_eq!(name_of(&s, &a), "Plan.md");
        crate::vfs::remove_file(s.abs("Plan.md")).unwrap();
        s.list();
        d.blocks[0].text = crate::model::RichText::plain("Second, more.");
        save_title(&mut s, &b, &mut d, "Plan", "Plan", false);
        assert_eq!(name_of(&s, &b), "Plan (2).md");
    }

    /// Characters a file system refuses, spaces and emoji.
    #[test]
    fn a_title_a_file_name_cannot_say_keeps_its_letters() {
        let lib = Lib::new("title-chars");
        let mut s = lib.open();
        let a = md_file(&mut s, "Cars.md", "Body.\n");
        let mut d = s.load_for_edit(&a, false).unwrap();
        for typing in [true, false] {
            save_title(&mut s, &a, &mut d, "Cars", "   ", typing);
            assert_eq!(name_of(&s, &a), "Cars.md");
        }
        save_title(&mut s, &a, &mut d, "Cars", "Why? a/b: c", true);
        let text = |s: &Store| crate::vfs::read_to_string(s.file_path(&a).unwrap()).unwrap();
        assert_eq!(
            (name_of(&s, &a).as_str(), text(&s).as_str()),
            ("Cars.md", "Body.\n")
        );
        save_title(&mut s, &a, &mut d, "Cars", "Why? a/b: c", false);
        assert_eq!(name_of(&s, &a), "Why？ a／b： c.md");
        assert_eq!(s.load(&a).unwrap().title.text, "Why? a/b: c");
        let named = text(&s);
        save_title(&mut s, &a, &mut d, "Why? a/b: c", "Why? a/b: c", false);
        assert_eq!(
            (name_of(&s, &a).as_str(), text(&s)),
            ("Why？ a／b： c.md", named)
        );
        save_title(&mut s, &a, &mut d, "Why? a/b: c", "🎉", false);
        assert_eq!(name_of(&s, &a), "🎉.md");
        assert_eq!(s.load(&a).unwrap().title.text, "🎉");
    }

    /// A new note is not named after what is written in it.
    #[test]
    fn a_new_notes_first_words_do_not_name_it() {
        let lib = Lib::new("title-first-words");
        let mut s = lib.open();
        let a = s.create_markdown_in(&doc(""), "", None).unwrap();
        let mut d = s.load_for_edit(&a, false).unwrap();
        d.blocks = doc_with("", "First words of the note").blocks;
        save_title(&mut s, &a, &mut d, "", "", false);
        assert_eq!(name_of(&s, &a), "Untitled.md");
        assert_eq!(s.load(&a).unwrap().title.text, "");
    }

    /// The note's file is written and the library's own files cannot be (a full disk, a held sync
    /// folder): the note is made all the same, once, and a later save records it.
    #[cfg(unix)]
    #[test]
    fn a_new_note_that_cannot_be_recorded_is_still_made_once() {
        use std::os::unix::fs::PermissionsExt as _;
        let lib = Lib::new("new-note-unrecorded");
        let mut s = lib.open();
        let folder = s.create_folder("Essays", None).unwrap();
        let records = |mode: u32| {
            let dir = meta::dir(&lib.0);
            let inside = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path());
            for d in inside.filter(|p| p.is_dir()).chain([dir.clone()]) {
                std::fs::set_permissions(d, std::fs::Permissions::from_mode(mode)).unwrap();
            }
        };
        let files = |dir: &str| {
            let mut names: Vec<String> = std::fs::read_dir(lib.0.join(dir))
                .unwrap()
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.ends_with(".md"))
                .collect();
            names.sort();
            names
        };
        for (parent, dir) in [(None, ""), (Some(folder.as_str()), "Essays")] {
            records(0o555);
            let made = s.create_markdown_in(&doc_with("", "a"), "", parent);
            let listed = s.list();
            let mut saved = vec![];
            for words in ["ab", "abc"] {
                let id = made.as_ref().map(String::as_str).unwrap_or_default();
                saved.push(s.save(id, &doc_with("", words)).is_ok());
                // The app lists in the background, in a copy that knows no open notes.
                let mut listing = s.tree_writer();
                listing.list();
                assert!(s.adopt(listing), "the open note keeps its entry");
            }
            records(0o755);
            let id = made.expect("the file is there, so the note is made");
            assert_eq!(files(dir), ["Untitled.md"], "one file in {dir:?}");
            assert!(listed.iter().any(|e| e.id == id), "listed as itself");
            assert_eq!(saved, [false, false], "a save says that it is not recorded");
            s.save(&id, &doc_with("", "abcd")).unwrap();
            assert_eq!(files(dir), ["Untitled.md"], "still one in {dir:?}");
            assert_eq!(s.load(&id).unwrap().plain_text(), "abcd");
            assert!(lib.open().list().iter().any(|e| e.id == id), "recorded now");
        }
    }

    /// An empty name renames no note and no folder.
    #[test]
    fn an_empty_name_renames_nothing() {
        let lib = Lib::new("title-empty-rename");
        let mut s = lib.open();
        let f = s.create_folder("Essays", None).unwrap();
        let a = s.create_markdown_in(&doc("Parking"), "", Some(&f)).unwrap();
        let x = s.create_from(&doc("甲")).unwrap();
        for empty in ["", "   "] {
            s.rename(&f, empty).unwrap();
            s.rename(&a, empty).unwrap();
            s.rename(&x, empty).unwrap();
        }
        assert!(s.abs("Essays/Parking.md").fs_is_file() && !s.abs("Untitled").fs_exists());
        assert_eq!(name_of(&s, &x), "甲.xml");
        assert_eq!(s.load(&x).unwrap().title.text, "甲");
        // A DocxXML page keeps its title in the file: emptied there, its name stays.
        let mut d = s.load_for_edit(&x, false).unwrap();
        save_title(&mut s, &x, &mut d, "甲", "", false);
        assert_eq!(name_of(&s, &x), "甲.xml");
        save_title(&mut s, &x, &mut d, "甲", "乙丙", true);
        assert_eq!(name_of(&s, &x), "甲.xml");
        assert_eq!(s.load(&x).unwrap().title.text, "乙丙");
        save_title(&mut s, &x, &mut d, "甲", "乙丙", false);
        assert_eq!(name_of(&s, &x), "乙丙.xml");
    }

    /// 重命名 made off the window's thread (`src/tree_writes.rs`): a writer renames the folder
    /// by id while the window's library still holds the old paths. Taken over, the library
    /// opens and saves what is inside where it now is; not taken over, a save still lands
    /// there, as every write reads the index again under the lock.
    #[test]
    fn a_writers_rename_is_followed_by_id() {
        let lib = Lib::new("rename-writer");
        let mut s = lib.open();
        let f = s.create_folder("项目", None).unwrap();
        let a = s.create_from_in(&doc_with("甲", "一"), Some(&f)).unwrap();
        let b = s.create_from_in(&doc_with("乙", "二"), Some(&f)).unwrap();
        s.list();
        let mut open = s.load_for_edit(&a, false).unwrap();
        // Renamed twice before the window hears of either: each writer finds the folder by id.
        let (n, mut w) = (s.writes(), s.tree_writer());
        let journal = w.track_file_changes();
        w.rename(&f, "改过").unwrap();
        assert_eq!(journal.take().len(), 1);
        let mut w2 = s.tree_writer();
        w2.rename(&f, "再改").unwrap();
        let listed = w2.list();
        assert!(
            lib.0.join("再改/甲.xml").is_file()
                && !lib.0.join("项目").exists()
                && !lib.0.join("改过").exists()
        );
        assert_eq!(listed.iter().find(|e| e.id == f).unwrap().title, "再改");
        // The window's library still has the old path …
        assert_eq!(s.index[&a].rel, "项目/甲.xml");
        assert!(s.load(&b).is_err());
        // … yet a save from it lands in the renamed folder (the index is read again under the lock).
        open.blocks.push(crate::model::Block::text("改名途中写的"));
        s.save_editor(&a, &open).unwrap();
        assert!(
            crate::vfs::read_to_string(lib.0.join("再改/甲.xml"))
                .unwrap()
                .contains("改名途中写的")
        );
        assert!(!lib.0.join("项目").exists());
        // That save counted as a write: the writer is not taken over (`SharedStore::adopt_written` lists instead).
        assert_ne!(s.writes(), n);
        let n = s.writes();
        // Nothing written here since: the next writer is taken over, and a listing begun before it is not.
        let (mut early, mut w3) = (s.tree_writer(), s.tree_writer());
        early.list();
        w3.rename(&f, "定稿").unwrap();
        w3.list();
        assert_eq!(s.writes(), n);
        s.adopt(w3);
        assert_ne!(
            s.writes(),
            n,
            "a writer from before the rename could still be taken over"
        );
        assert_eq!(s.index[&b].rel, "定稿/乙.xml");
        assert_eq!(s.load(&b).unwrap().title.text, "乙");
        drop(early);
    }

    /// The background queue's moves and renames (`tree_writer`, taken over
    /// with `adopt`) land in this device's shards: read afresh from the disk,
    /// the library has them, and no whole device file comes back.
    #[test]
    fn a_writers_moves_and_renames_land_in_the_shards() {
        let lib = Lib::new("writer-shards");
        let mut s = lib.open();
        let f = s.create_folder("项目", None).unwrap();
        let g = s.create_folder("归档", None).unwrap();
        let a = s.create_from_in(&doc_with("甲", "一"), Some(&f)).unwrap();
        s.list();
        let mut w = s.tree_writer();
        w.rename(&f, "改过").unwrap();
        w.move_in_tree(&a, Some(&g), None).unwrap();
        w.list();
        s.adopt(w);
        assert_eq!(s.index[&a].rel, "归档/甲.xml");
        let d = lib.0.join(".delu/library/meta");
        let me = s.me.id.clone();
        assert!(d.join(&me).fs_is_dir() && !d.join(format!("{me}.json")).fs_exists());
        let mut warnings = vec![];
        let m = meta::load(&lib.0, &me, &mut warnings);
        assert_eq!(
            m.get(&a, "path").and_then(|v| v.as_str()),
            Some("归档/甲.xml")
        );
        assert_eq!(m.get(&f, "path").and_then(|v| v.as_str()), Some("改过/"));
        let mut fresh = lib.open();
        let listed = fresh.list();
        assert_eq!(listed.iter().find(|e| e.id == f).unwrap().title, "改过");
        assert_eq!(
            listed
                .iter()
                .find(|e| e.id == a)
                .unwrap()
                .meta
                .parent
                .as_deref(),
            Some(g.as_str())
        );
    }

    /// A rename that cannot be made (the folder above is read-only) leaves the folder, its
    /// pages and the index as they were: the window puts the old name back from this.
    #[cfg(unix)]
    #[test]
    fn a_failed_rename_changes_nothing() {
        let lib = Lib::new("rename-fails");
        let mut s = lib.open();
        let outer = s.create_folder("外", None).unwrap();
        let inner = s.create_folder("内", Some(&outer)).unwrap();
        let a = s.create_from_in(&doc("甲"), Some(&inner)).unwrap();
        s.list();
        let dir = lib.0.join("外");
        let mut guard = PermGuard::new();
        guard.freeze(&dir, 0o555);
        let mut w = s.tree_writer();
        let journal = w.track_file_changes();
        let r = w.rename(&inner, "新名");
        let listed = w.list();
        guard.thaw();
        assert!(r.is_err());
        assert!(journal.take().is_empty());
        assert!(lib.0.join("外/内/甲.xml").is_file() && !lib.0.join("外/新名").exists());
        assert_eq!(listed.iter().find(|e| e.id == inner).unwrap().title, "内");
        assert_eq!(w.index[&a].rel, "外/内/甲.xml");
    }

    /// On Windows a folder holding a file another program has open (no share
    /// for delete) cannot be renamed: the rename fails and leaves everything as
    /// it was, as when its folder is read-only.
    #[cfg(windows)]
    #[test]
    fn a_rename_held_up_by_an_open_file_changes_nothing() {
        use std::os::windows::fs::OpenOptionsExt;
        let lib = Lib::new("rename-held");
        let mut s = lib.open();
        let outer = s.create_folder("外", None).unwrap();
        let inner = s.create_folder("内", Some(&outer)).unwrap();
        let a = s.create_from_in(&doc("甲"), Some(&inner)).unwrap();
        s.list();
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(lib.0.join("外/内/甲.xml"))
            .unwrap();
        let mut w = s.tree_writer();
        let journal = w.track_file_changes();
        let r = w.rename(&inner, "新名");
        let listed = w.list();
        drop(held);
        assert!(r.is_err(), "a folder with a file held open was renamed");
        assert!(journal.take().is_empty());
        assert!(lib.0.join("外/内/甲.xml").is_file() && !lib.0.join("外/新名").exists());
        assert_eq!(listed.iter().find(|e| e.id == inner).unwrap().title, "内");
        assert_eq!(w.index[&a].rel, "外/内/甲.xml");
        // Let go, the same rename goes through.
        let mut w = s.tree_writer();
        w.rename(&inner, "新名").unwrap();
        assert!(lib.0.join("外/新名/甲.xml").is_file());
    }

    /// The window's save writes a new title but leaves the file's name (and the links to it)
    /// A page renamed by a `tree_writer` while the window's library walks its folders for
    /// `list` (as on a slow machine: the walk sees the old file, the index under the lock the
    /// new one) keeps its id: `list` walks again rather than drop the page and list its new
    /// file as a page it has never seen.
    #[test]
    fn a_rename_made_while_listing_keeps_the_page() {
        let lib = Lib::new("rename-while-listing");
        let mut s = lib.open();
        let a = s.create_from(&doc("未命名")).unwrap();
        let b = s.create_from(&doc("别的")).unwrap();
        s.list();
        let mut d = s.load_for_edit(&a, false).unwrap();
        d.title = crate::model::RichText::plain("自检");
        assert!(s.save_editor_naming_later(&a, &d).unwrap().1);
        let mut w = s.tree_writer();
        let renamed = a.clone();
        AFTER_WALK.with(|h| {
            *h.borrow_mut() = Some(Box::new(move || w.follow_name(&renamed, "自检").unwrap()))
        });
        let listed = s.list();
        assert!(
            AFTER_WALK.with(|h| h.borrow().is_none()),
            "the write did not run inside list"
        );
        assert!(lib.0.join("自检.xml").is_file() && !lib.0.join("未命名.xml").exists());
        let ids: Vec<&str> = listed
            .iter()
            .filter(|e| e.meta.folder.is_none())
            .map(|e| e.id.as_str())
            .collect();
        assert_eq!(ids.len(), 2, "a page was dropped or listed twice: {ids:?}");
        assert!(
            ids.contains(&a.as_str()) && ids.contains(&b.as_str()),
            "the renamed page lost its id: {ids:?}"
        );
        assert_eq!(s.index[&a].rel, "自检.xml");
        assert!(s.file_path(&a).is_some_and(|p| p.is_file()));
    }

    /// to `follow_name`, which reads the title from the file: a later save is never undone.
    #[test]
    fn the_editors_save_names_the_file_later() {
        let lib = Lib::new("name-later");
        let mut s = lib.open();
        let a = s.create_from(&doc("甲")).unwrap();
        let mut other = doc("乙");
        other.blocks.push(crate::model::Block::text(""));
        other.blocks[0].text.push(
            "甲",
            crate::model::Marks {
                link: Some("甲.xml".into()),
                ..Default::default()
            },
        );
        let b = s.create_from(&other).unwrap();
        s.list();
        let mut d = s.load_for_edit(&a, false).unwrap();
        // The same title: nothing to follow.
        d.blocks.push(crate::model::Block::text("正文"));
        assert!(!s.save_editor_naming_later(&a, &d).unwrap().1);
        s.list();
        // A new title: written, the file stays where it is.
        d.title = crate::model::RichText::plain("新题");
        assert!(s.save_editor_naming_later(&a, &d).unwrap().1);
        assert!(lib.0.join("甲.xml").is_file() && !lib.0.join("新题.xml").exists());
        assert!(
            crate::vfs::read_to_string(lib.0.join("甲.xml"))
                .unwrap()
                .contains("新题")
        );
        // Typed on and saved again before the name followed: the name is the title on disk, not the one queued.
        d.title = crate::model::RichText::plain("新题二");
        assert!(s.save_editor_naming_later(&a, &d).unwrap().1);
        let mut w = s.tree_writer();
        w.follow_name(&a, "新题").unwrap();
        assert!(
            lib.0.join("新题二.xml").is_file()
                && !lib.0.join("甲.xml").exists()
                && !lib.0.join("新题.xml").exists()
        );
        assert_eq!(w.load(&b).unwrap().links(), ["新题二.xml"]);
        // Followed again (the window made it itself meanwhile): nothing changes.
        w.follow_name(&a, "新题二").unwrap();
        assert!(lib.0.join("新题二.xml").is_file());
        // The window's library saves on at the new name without being told.
        d.blocks.push(crate::model::Block::text("改名后"));
        assert!(!s.save_editor_naming_later(&a, &d).unwrap().1);
        assert!(
            crate::vfs::read_to_string(lib.0.join("新题二.xml"))
                .unwrap()
                .contains("改名后")
        );
        // A Markdown file's title is only its name: the save leaves it, `follow_name` is given it.
        crate::vfs::write(lib.0.join("笔记.md"), "内容\n").unwrap();
        s.list();
        let m = s
            .index
            .iter()
            .find(|(_, m)| m.rel == "笔记.md")
            .map(|(k, _)| k.clone())
            .unwrap();
        let mut md = s.load_for_edit(&m, false).unwrap();
        md.title = crate::model::RichText::plain("改名笔记");
        assert!(s.save_editor_naming_later(&m, &md).unwrap().1);
        assert!(lib.0.join("笔记.md").is_file());
        s.follow_name(&m, "改名笔记").unwrap();
        assert!(lib.0.join("改名笔记.md").is_file() && !lib.0.join("笔记.md").exists());
        // Any other save follows the title itself, as before.
        d.title = crate::model::RichText::plain("末题");
        s.save_editor(&a, &d).unwrap();
        assert!(lib.0.join("末题.xml").is_file());
    }

    /// What every page of the library points at, by the name of the page: the documents it
    /// mentions and links to, and its pictures. Every one has to be there: a mention names a
    /// page of the library, a link's and a picture's file is on disk.
    fn points_at(s: &Store) -> BTreeMap<String, Vec<String>> {
        let name = |rel: &str| base_name(rel).to_string();
        let mut out = BTreeMap::new();
        for (id, m) in s.index.iter().filter(|(_, m)| m.folder.is_none()) {
            let doc = s.load(id).unwrap();
            let dir = parent_rel(&m.rel);
            let mut at: Vec<String> = vec![];
            for l in doc.doc_links() {
                at.push(format!(
                    "@{}",
                    name(
                        &s.index
                            .get(&l.target)
                            .unwrap_or_else(|| panic!("{}: a mention of nothing", m.rel))
                            .rel
                    )
                ));
            }
            for l in doc.links().iter().filter(|l| layout::file_link(l)) {
                let to = layout::link_path(dir, l).unwrap();
                assert!(
                    s.abs(&to).fs_is_file(),
                    "{}: link {l} finds no file at {to}",
                    m.rel
                );
                at.push(format!(">{}", name(&to)));
            }
            for src in doc.asset_sources() {
                assert!(
                    Path::new(&src).fs_is_file(),
                    "{}: picture {src} is not there",
                    m.rel
                );
                at.push(format!("!{}", name(&src.replace('\\', "/"))));
            }
            at.sort();
            out.insert(name(&m.rel), at);
        }
        out
    }

    /// Renaming or moving a folder, or a page out of one, keeps every mention, link and
    /// picture pointing at what it pointed at (docs/architecture/FORMAT.md: a mention and a link are
    /// relative to the file, a Markdown file's pictures too, a DocxXML page's to the library),
    /// for files the app has never saved as well. What is inside a folder that moves whole
    /// keeps its depth: only files with a link across its edge are written.
    #[test]
    fn folder_order_lines_follow_a_rename() {
        let moved = vec![(
            "Essays/Old name.md".to_string(),
            "Old name".to_string(),
            "Essays/New name.md".to_string(),
        )];
        let text = "# order\nEssays +\nEssays/Old name\n- Essays/Old name.md\nOld name\nOther\n";
        let (out, changed) = rewrite_folder_order(text, &moved, &[]);
        assert!(changed);
        assert_eq!(
            out,
            "# order\nEssays +\nEssays/New name\n- Essays/New name.md\nNew name\nOther\n"
        );
        assert!(!rewrite_folder_order("Other\n", &moved, &[]).1);
        // C04-16: a file with Windows line endings keeps them.
        let crlf = "# order\r\nEssays/Old name\r\nOther\r\n";
        assert_eq!(
            rewrite_folder_order(crlf, &moved, &[]).0,
            "# order\r\nEssays/New name\r\nOther\r\n"
        );
    }

    /// QA 33: a folder's own line is rewritten where it stands, with its marks, and so are the
    /// lines of the folders under it.
    #[test]
    fn folder_order_lines_follow_a_folder_rename() {
        let dirs = vec![("Essays".to_string(), "Essays QA".to_string())];
        let text = "Inbox\nEssays +\n- Essays/Drafts\nEssays/Sub +\nessays/*\nEssaysX\n- Essays\nJournal\n";
        let (out, changed) = rewrite_folder_order(text, &[], &dirs);
        assert!(changed);
        assert_eq!(
            out,
            "Inbox\nEssays QA +\n- Essays QA/Drafts\nEssays QA/Sub +\nEssays QA/*\nEssaysX\n- Essays QA\nJournal\n"
        );
        assert!(!rewrite_folder_order("Other\n", &[], &dirs).1);
    }

    /// QA 33: renaming a folder keeps its place in `.delu/folder-order` after a reload, its
    /// hidden mark and its nested folders.
    #[test]
    fn a_folder_rename_keeps_its_place_in_the_folder_order_on_disk() {
        let lib = Lib::new("folder-order-folder-rename");
        for (rel, text) in [
            ("Inbox/I.md", "i\n"),
            ("Essays/Alpha.md", "alpha\n"),
            ("Essays/Sub/Deep.md", "deep\n"),
            ("Journal/J.md", "j\n"),
            ("Secret/S.md", "s\n"),
            (
                ".delu/folder-order",
                "Inbox\nEssays +\nEssays/Sub\nEssays/Alpha\n- Secret\nJournal\n",
            ),
        ] {
            let p = lib.0.join(rel);
            crate::vfs::create_dir_all(p.parent().unwrap()).unwrap();
            crate::vfs::write(p, text).unwrap();
        }
        let mut s = lib.open();
        s.list();
        let folder = |s: &Store, rel: &str| {
            s.index
                .iter()
                .find(|(_, m)| m.folder.is_some() && m.rel == rel)
                .map(|(k, _)| k.clone())
                .unwrap()
        };
        let id = folder(&s, "Essays");
        s.rename(&id, "Essays QA").unwrap();
        let id = folder(&s, "Secret");
        s.rename(&id, "Vault").unwrap();
        drop(s);
        let order = crate::vfs::read_to_string(lib.0.join(".delu/folder-order")).unwrap();
        assert_eq!(
            order,
            "Inbox\nEssays QA +\nEssays QA/Sub\nEssays QA/Alpha\n- Vault\nJournal\n"
        );
    }

    /// QA 21: a note renamed by its title keeps its line in `.delu/folder-order`, so a reload
    /// (the order is read again from disk) still lists it.
    #[test]
    fn a_title_rename_updates_the_folder_order_on_disk() {
        let lib = Lib::new("folder-order-rename");
        for (rel, text) in [
            ("Essays/Alpha.md", "alpha\n"),
            ("Essays/Beta.md", "beta\n"),
            (
                ".delu/folder-order",
                "Essays +\nEssays/Beta\nEssays/Alpha\n",
            ),
        ] {
            let p = lib.0.join(rel);
            crate::vfs::create_dir_all(p.parent().unwrap()).unwrap();
            crate::vfs::write(p, text).unwrap();
        }
        let mut s = lib.open();
        s.list();
        let id = s
            .index
            .iter()
            .find(|(_, m)| m.rel == "Essays/Beta.md")
            .map(|(k, _)| k.clone())
            .unwrap();
        s.rename(&id, "Gamma").unwrap();
        drop(s);
        let order = crate::vfs::read_to_string(lib.0.join(".delu/folder-order")).unwrap();
        assert_eq!(order, "Essays +\nEssays/Gamma\nEssays/Alpha\n");
        let mut s = lib.open();
        let rels: Vec<String> = s.list().iter().map(|m| m.meta.rel.clone()).collect();
        assert!(rels.iter().any(|r| r == "Essays/Gamma.md"), "{rels:?}");
        assert!(!rels.iter().any(|r| r == "Essays/Beta.md"));
    }

    #[test]
    fn renames_and_moves_keep_every_link_and_picture() {
        let lib = Lib::new("links-round-trip");
        let w = |rel: &str, text: &str| {
            let p = lib.0.join(rel);
            crate::vfs::create_dir_all(p.parent().unwrap()).unwrap();
            crate::vfs::write(p, text).unwrap();
        };
        let cite =
            |href: &str| format!("<cite type=\"doc\" href=\"{href}\" file-type=\"docx\">x</cite>");
        w(".assets/a.png", "png");
        w("P/img/p.png", "png");
        w(
            "P/A.xml",
            &format!(
                "<title>A</title>\n<p>{} {} <a href=\"B.xml\">b</a> <a href=\"sub/C.md\">c</a> <a href=\"../Out.md\">o</a></p>\n<img src=\".assets/a.png\"/>\n<img src=\"P/img/p.png\"/>\n",
                cite("B.xml"),
                cite("../Out.xml")
            ),
        );
        w("P/B.xml", "<title>B</title>\n<p>b</p>\n");
        w(
            "P/N.md",
            "![p](img/p.png)\n\n![a](../.assets/a.png)\n\n[B](B.xml) [C](sub/C.md) [Out](../Out.xml)\n",
        );
        w(
            "P/sub/C.md",
            "![p](../img/p.png)\n\n![a](../../.assets/a.png)\n\n[A](../A.xml) [Out](../../Out.md)\n",
        );
        w(
            "Out.xml",
            &format!(
                "<title>Out</title>\n<p>{} <a href=\"P/N.md\">n</a></p>\n<img src=\".assets/a.png\"/>\n",
                cite("P/A.xml")
            ),
        );
        w(
            "Out.md",
            "![p](P/img/p.png)\n\n[N](P/N.md) [C](P/sub/C.md)\n",
        );
        w("Q/Keep.md", "keep\n");
        let mut s = lib.open();
        s.list();
        let id = |rel: &str, s: &Store| {
            s.index
                .iter()
                .find(|(_, m)| m.rel == rel)
                .map(|(k, _)| k.clone())
                .unwrap_or_else(|| panic!("no {rel}"))
        };
        let before = points_at(&s);
        assert_eq!(
            before["A.xml"],
            [
                "!a.png", "!p.png", ">B.xml", ">C.md", ">Out.md", "@B.xml", "@Out.xml"
            ]
        );
        assert_eq!(
            before["N.md"],
            ["!a.png", "!p.png", ">B.xml", ">C.md", ">Out.xml"]
        );
        assert_eq!(before["C.md"], ["!a.png", "!p.png", ">A.xml", ">Out.md"]);
        assert_eq!(before["Out.xml"], ["!a.png", ">N.md", "@A.xml"]);
        assert_eq!(before["Out.md"], ["!p.png", ">C.md", ">N.md"]);
        let text = |rel: &str| crate::vfs::read_to_string(lib.0.join(rel)).unwrap();
        let inside: Vec<(&str, String)> = ["B.xml", "N.md", "sub/C.md"]
            .into_iter()
            .map(|f| (f, text(&format!("P/{f}"))))
            .collect();
        // 重命名: the folder keeps its place, so nothing in it is written but the page whose picture is named from the library's top;
        // outside it, the pages pointing into it.
        s.rename(&id("P", &s), "R").unwrap();
        for (f, was) in &inside {
            assert_eq!(
                &text(&format!("R/{f}")),
                was,
                "{f} was rewritten by a rename of its folder"
            );
        }
        assert!(
            text("R/A.xml").contains("src=\"R/img/p.png\"")
                && text("Out.md").contains("(R/img/p.png)")
                && text("Out.xml").contains("href=\"R/A.xml\"")
        );
        assert_eq!(points_at(&s), before);
        s.list();
        assert_eq!(points_at(&s), before);
        // 移动到 another folder, one level down: links across its edge get one `../` more, those inside stay.
        s.set_parent(&id("R", &s), Some(&id("Q", &s))).unwrap();
        assert_eq!(points_at(&s), before);
        assert_eq!(text("Q/R/B.xml"), inside[0].1);
        assert!(
            text("Q/R/N.md").contains("(img/p.png)")
                && text("Q/R/N.md").contains("(../../.assets/a.png)")
                && text("Q/R/N.md").contains("(../../Out.xml)")
        );
        assert!(
            text("Q/R/sub/C.md").contains("(../img/p.png)")
                && text("Q/R/sub/C.md").contains("(../A.xml)")
        );
        // A page moved out of its folder alone: its pictures and the pages beside it stay behind.
        s.list();
        s.set_parent(&id("Q/R/N.md", &s), None).unwrap();
        assert_eq!(points_at(&s), before);
        assert!(
            text("N.md").contains("(Q/R/img/p.png)")
                && text("N.md").contains("(.assets/a.png)")
                && text("N.md").contains("(Q/R/B.xml)")
        );
        s.set_parent(&id("Q/R/A.xml", &s), None).unwrap();
        assert_eq!(points_at(&s), before);
        // … and back in, then the folder back to the top under its first name: as it began.
        let r = id("Q/R", &s);
        s.set_parent(&id("N.md", &s), Some(&r)).unwrap();
        s.set_parent(&id("A.xml", &s), Some(&r)).unwrap();
        s.set_parent(&r, None).unwrap();
        s.rename(&r, "P").unwrap();
        assert_eq!(points_at(&s), before);
        for (f, was) in &inside {
            assert_eq!(
                &text(&format!("P/{f}")),
                was,
                "{f} did not come back as it was"
            );
        }
        assert_eq!(
            text("Out.md"),
            "![p](P/img/p.png)\n\n[N](P/N.md) [C](P/sub/C.md)\n"
        );
    }

    /// "Linked here" comes from the listing's parsed `[[…]]` links, so opening a note reads no file:
    /// `[[page]]`, `[[page|alias]]` and `![[page]]` count; a heading link and wiki syntax in a code
    /// span do not, as the old whole-file text scan also did not (the code span, however, it did).
    #[test]
    fn wiki_backlinks_come_from_the_listing() {
        let (_lib, mut s) = lib_with(
            "wiki-backlinks",
            &[
                ("Target.md", "# Target\n"),
                ("plain.md", "See [[Target]] and [[Target|the target]].\n"),
                ("embed.md", "![[Target]]\n"),
                ("heading.md", "See [[Target#Heading]].\n"),
                ("code.md", "`[[Target]]` is code.\n"),
                ("other.md", "[[Elsewhere]]\n"),
            ],
        );
        s.list();
        let ids: Vec<String> = s
            .linking_pages("Target", Path::new(""))
            .into_iter()
            .map(str::to_owned)
            .collect();
        let listed = s.list();
        let mut found: Vec<String> = listed
            .iter()
            .filter(|e| ids.contains(&e.id))
            .map(|e| e.meta.rel.clone())
            .collect();
        found.sort();
        assert_eq!(found, ["embed.md", "plain.md"]);
    }

    /// Plain links to files (#67), in DocxXML and in Markdown, follow a move
    /// of the file, of what they point at or of a folder holding either; an
    /// open editor takes the rewritten links before it saves.
    /// #522: moving and renaming a page rewrites the `[[…]]` links to it in Markdown files as it does
    /// the standard ones: by path in the vault, from the file, and by name; an alias and a heading
    /// stay; `[[…]]` in code is text and stays; undoing the move and rename puts the old links back.
    #[test]
    fn moves_rewrite_wiki_links() {
        let lib = Lib::new("wiki-moves");
        let w = |rel: &str, text: &str| {
            let p = lib.0.join(rel);
            crate::vfs::create_dir_all(p.parent().unwrap()).unwrap();
            crate::vfs::write(p, text).unwrap();
        };
        // The whole library is the vault.
        crate::vfs::create_dir_all(lib.0.join(".obsidian")).unwrap();
        w("projects/Plan.md", "plan\n");
        w("archive/Old.md", "old\n");
        let index = "# Index\n\n- [[projects/Plan|the plan]]\n- [[projects/Plan#Goals]]\n- [[Plan]]\n- [[../projects/Plan.md]]\n- [standard](../projects/Plan.md)\n- `[[Plan]]` in code\n\n```\n[[projects/Plan]]\n```\n";
        w("notes/Index.md", index);
        let mut s = lib.open();
        s.list();
        let by_rel = |rel: &str, s: &Store| {
            s.index
                .iter()
                .find(|(_, m)| m.rel == rel)
                .map(|(k, _)| k.clone())
                .unwrap()
        };
        let text = || crate::vfs::read_to_string(lib.0.join("notes/Index.md")).unwrap();
        let journal = s.track_file_changes();
        let plan = by_rel("projects/Plan.md", &s);
        s.set_parent(&plan, Some(&by_rel("archive", &s))).unwrap();
        assert_eq!(
            text(),
            "# Index\n\n- [[archive/Plan|the plan]]\n- [[archive/Plan#Goals]]\n- [[Plan]]\n- [[../archive/Plan.md]]\n- [standard](../archive/Plan.md)\n- `[[Plan]]` in code\n\n```\n[[projects/Plan]]\n```\n"
        );
        s.rename(&plan, "Roadmap").unwrap();
        assert_eq!(
            text(),
            "# Index\n\n- [[archive/Roadmap|the plan]]\n- [[archive/Roadmap#Goals]]\n- [[Roadmap]]\n- [[../archive/Roadmap.md]]\n- [standard](../archive/Roadmap.md)\n- `[[Plan]]` in code\n\n```\n[[projects/Plan]]\n```\n"
        );
        // The folder renamed: the vault paths through it follow, the name alone reads the same.
        s.rename(&by_rel("archive", &s), "Done").unwrap();
        assert_eq!(
            text(),
            "# Index\n\n- [[Done/Roadmap|the plan]]\n- [[Done/Roadmap#Goals]]\n- [[Roadmap]]\n- [[../Done/Roadmap.md]]\n- [standard](../Done/Roadmap.md)\n- `[[Plan]]` in code\n\n```\n[[projects/Plan]]\n```\n"
        );
        s.apply_file_history(&journal.take(), false).unwrap();
        assert_eq!(text(), index, "undo puts the links back");
    }

    /// `![[…]]` embeds of a page follow it as `[[…]]` links do; a vault set not to
    /// update links (Obsidian's `alwaysUpdateLinks`: false) keeps both as they are.
    #[test]
    fn pictures_in_an_obsidian_vault_go_where_the_vault_keeps_attachments() {
        let lib = Lib::new("vault-attach");
        let w = |rel: &str, text: &str| {
            let p = lib.0.join(rel);
            crate::vfs::create_dir_all(p.parent().unwrap()).unwrap();
            crate::vfs::write(p, text).unwrap();
        };
        w(
            ".obsidian/app.json",
            r#"{"attachmentFolderPath":"attachments"}"#,
        );
        w("Notes/Page.md", "intro\n");
        w("Plain/Doc.md", "intro\n");
        let mut s = lib.open();
        s.list();
        let by_rel = |rel: &str, s: &Store| {
            s.index
                .iter()
                .find(|(_, m)| m.rel == rel)
                .map(|(k, _)| k.clone())
                .unwrap()
        };
        // As pasting leaves them: a picture named by a uuid in `.assets`, one that came from a file, an attachment.
        let assets = Store::assets_in(&lib.0);
        let pasted = assets.join(format!("{}.png", uuid::Uuid::new_v4()));
        let named = assets.join("1a2b3c4d-diagram.png");
        crate::vfs::create_dir_all(&assets).unwrap();
        for p in [&pasted, &named] {
            crate::vfs::write(p, b"png").unwrap();
        }
        w("attachments/diagram.png", "taken");
        let page = by_rel("Notes/Page.md", &s);
        let mut doc = s.load(&page).unwrap();
        use crate::model::{Align, Block, BlockKind, RichText};
        let img = |src: &Path| {
            let mut b = Block::new(
                BlockKind::Image {
                    src_kind: "src".into(),
                    src: src.to_string_lossy().into_owned(),
                    width: None,
                    height: None,
                    caption: None,
                    crop: None,
                },
                RichText::default(),
            );
            b.align = Align::Center;
            b
        };
        doc.blocks.push(img(&pasted));
        doc.blocks.push(img(&named));
        s.save(&page, &doc).unwrap();
        let text = crate::vfs::read_to_string(lib.0.join("Notes/Page.md")).unwrap();
        let lines: Vec<&str> = text.lines().filter(|l| l.starts_with("![[")).collect();
        assert!(
            lines.len() == 2
                && lines[0].starts_with("![[Pasted image 20")
                && lines[1] == "![[diagram 1.png]]",
            "{text}"
        );
        let name = lines[0].trim_start_matches("![[").trim_end_matches("]]");
        assert!(
            lib.0.join("attachments").join(name).fs_is_file()
                && lib.0.join("attachments/diagram 1.png").fs_is_file()
        );
        assert_eq!(
            crate::vfs::read_to_string(lib.0.join("attachments/diagram.png")).unwrap(),
            "taken"
        );
        // Saved again, the same copies: nothing more is made.
        s.save(&page, &doc).unwrap();
        assert_eq!(
            crate::vfs::read_to_string(lib.0.join("Notes/Page.md")).unwrap(),
            text
        );
        assert_eq!(
            crate::vfs::read_dir(lib.0.join("attachments"))
                .unwrap()
                .count(),
            3
        );
        // Read back, they are pictures (in the attachment folder).
        let back = s.load(&page).unwrap();
        assert_eq!(
            back.blocks
                .iter()
                .filter(|b| matches!(b.kind, BlockKind::Image { .. }))
                .count(),
            2
        );

        // Markdown links, beside the file, from the file.
        w(
            ".obsidian/app.json",
            r#"{"attachmentFolderPath":"./img","useMarkdownLinks":true,"newLinkFormat":"relative"}"#,
        );
        let plain = by_rel("Plain/Doc.md", &s);
        let mut doc = s.load(&plain).unwrap();
        doc.blocks.push(img(&named));
        s.save(&plain, &doc).unwrap();
        let text = crate::vfs::read_to_string(lib.0.join("Plain/Doc.md")).unwrap();
        assert!(text.ends_with("![](img/diagram.png)\n"), "{text}");
        assert!(lib.0.join("Plain/img/diagram.png").fs_is_file());
    }

    #[test]
    fn a_new_library_keeps_its_local_files_out_of_git_once() {
        let lib = Lib::new("delu-gitignore");
        let ignore = lib.0.join(INTERNAL).join(".gitignore");
        drop(lib.open());
        let g = crate::vfs::read_to_string(&ignore).unwrap();
        assert_eq!(g, delu_annot::library_gitignore());
        // The library's scanner reads it as git does: this computer's own stays out.
        let rules = [crate::shown::Ignore::parse("", &g)];
        for (path, dir) in [
            ("index.json", false),
            ("history", true),
            ("settings.json", false),
        ] {
            assert!(crate::shown::ignored(&rules, path, dir), "{path}");
        }
        // The person's own rules stay: it is not written again, nor brought back.
        crate::vfs::write(&ignore, "mine\n").unwrap();
        drop(lib.open());
        assert_eq!(crate::vfs::read_to_string(&ignore).unwrap(), "mine\n");
        crate::vfs::remove_file(&ignore).unwrap();
        drop(lib.open());
        assert!(!ignore.fs_exists());
    }

    #[test]
    fn moves_rewrite_wiki_embeds_unless_the_vault_says_not_to() {
        let lib = Lib::new("wiki-embeds");
        let w = |rel: &str, text: &str| {
            let p = lib.0.join(rel);
            crate::vfs::create_dir_all(p.parent().unwrap()).unwrap();
            crate::vfs::write(p, text).unwrap();
        };
        crate::vfs::create_dir_all(lib.0.join(".obsidian")).unwrap();
        w("Plan.md", "plan\n");
        let index = "![[Plan]]\n\nsee ![[Plan#Goals]] and [[Plan]]\n\n![[Other]] `![[Plan]]`\n";
        w("Index.md", index);
        let mut s = lib.open();
        s.list();
        let by_rel = |rel: &str, s: &Store| {
            s.index
                .iter()
                .find(|(_, m)| m.rel == rel)
                .map(|(k, _)| k.clone())
                .unwrap()
        };
        let text = || crate::vfs::read_to_string(lib.0.join("Index.md")).unwrap();
        let plan = by_rel("Plan.md", &s);
        s.rename(&plan, "Roadmap").unwrap();
        assert_eq!(
            text(),
            "![[Roadmap]]\n\nsee ![[Roadmap#Goals]] and [[Roadmap]]\n\n![[Other]] `![[Plan]]`\n"
        );
        w(".obsidian/app.json", r#"{"alwaysUpdateLinks": false}"#);
        s.rename(&plan, "Later").unwrap();
        assert_eq!(
            text(),
            "![[Roadmap]]\n\nsee ![[Roadmap#Goals]] and [[Roadmap]]\n\n![[Other]] `![[Plan]]`\n"
        );
    }

    #[test]
    fn moves_keep_file_links() {
        let lib = Lib::new("file-links");
        let mut s = lib.open();
        let linked = |text: &str, url: &str| {
            let mut b = crate::model::Block::text("");
            b.text.push(
                text,
                crate::model::Marks {
                    link: Some(url.into()),
                    ..Default::default()
                },
            );
            b
        };
        let mut x = doc("甲");
        x.blocks = vec![
            linked("报告", "附件/报告%201.pdf"),
            linked("乙", "./乙.md#小节"),
            linked("网页", "https://example.com/a.pdf"),
            linked("本页", "#标题"),
        ];
        let a = s.create_from(&x).unwrap();
        s.load_for_edit(&a, false).unwrap();
        crate::vfs::create_dir_all(lib.0.join("附件")).unwrap();
        crate::vfs::write(lib.0.join("附件/报告 1.pdf"), b"%PDF").unwrap();
        // A folder shows once it holds a page (`Scan::empty`).
        crate::vfs::write(lib.0.join("附件/说明.md"), "附件\n").unwrap();
        let md = "---\ntags: [x]\n---\n见 [甲](%E7%94%B2.xml)  和 [报告](附件/报告%201.pdf)\n\n* 原样   保留\n";
        crate::vfs::write(lib.0.join("乙.md"), md).unwrap();
        let entries = s.list();
        let id = |rel: &str, s: &Store| {
            s.index
                .iter()
                .find(|(_, m)| m.rel == rel)
                .map(|(k, _)| k.clone())
                .unwrap()
        };
        let (b, files) = (id("乙.md", &s), id("附件", &s));
        assert!(entries.iter().any(|e| e.id == b));
        let f = s.create_folder("夹", None).unwrap();
        s.set_parent(&a, Some(&f)).unwrap();
        let links = |s: &Store, id: &str| s.load(id).unwrap().links();
        assert_eq!(
            links(&s, &a),
            [
                "../附件/报告%201.pdf",
                "../乙.md#小节",
                "https://example.com/a.pdf",
                "#标题"
            ]
        );
        // Only the link changed in the Markdown file: front matter and the other lines as they were.
        assert_eq!(
            crate::vfs::read_to_string(s.abs("乙.md")).unwrap(),
            md.replace("%E7%94%B2.xml", "夹/甲.xml")
        );
        // The open editor of 甲 still has the old links: saving them as they are is refused …
        assert!(s.save(&a, &x).is_err());
        // … it follows them first, and then saves.
        let map = s.follow_moved_links(&a).unwrap();
        assert_eq!(map.len(), 2);
        x.map_links(&mut |l| map.get(l).cloned());
        s.save(&a, &x).unwrap();
        assert_eq!(
            links(&s, &a),
            [
                "../附件/报告%201.pdf",
                "../乙.md#小节",
                "https://example.com/a.pdf",
                "#标题"
            ]
        );
        assert!(s.follow_moved_links(&a).is_none());
        // A folder holding the target moves: the links into it follow.
        s.set_parent(&files, Some(&f)).unwrap();
        assert!(s.abs("夹/附件/报告 1.pdf").fs_is_file());
        assert_eq!(links(&s, &a)[0], "附件/报告%201.pdf");
        assert_eq!(links(&s, &b), ["夹/甲.xml", "夹/附件/报告%201.pdf"]);
        // Renaming the folder holding both: links between them stay, the one from outside follows.
        s.rename(&f, "新夹").unwrap();
        assert_eq!(links(&s, &a)[..2], ["附件/报告%201.pdf", "../乙.md#小节"]);
        assert_eq!(links(&s, &b), ["新夹/甲.xml", "新夹/附件/报告%201.pdf"]);
    }

    #[test]
    fn file_link_paths() {
        assert_eq!(
            layout::link_path("工作", "../附件/周%20报.pdf#p2").as_deref(),
            Some("附件/周 报.pdf")
        );
        assert_eq!(
            layout::link_path("", "../外面/a.pdf").as_deref(),
            Some("../外面/a.pdf")
        );
        assert_eq!(layout::link_path("a", "https://x.y/z.pdf"), None);
        assert_eq!(layout::link_path("a", "#小节"), None);
        let none = |_: &str| None;
        // Out of the library: still the same file from the new place.
        assert_eq!(
            layout::rebase_link("甲", "乙/丙", "../../外面/a.pdf", &none).as_deref(),
            Some("../../../外面/a.pdf")
        );
        assert_eq!(layout::rebase_link("甲", "甲", "./a.pdf", &none), None);
        assert_eq!(
            layout::rebase_link("", "甲", "./a b.pdf?x#y", &none).as_deref(),
            Some("../a b.pdf?x#y")
        );
        let moved = |p: &str| (p == "a b.pdf").then(|| "夹/a b.pdf".to_string());
        assert_eq!(
            layout::rebase_link("", "", "./a%20b.pdf", &moved).as_deref(),
            Some("./夹/a%20b.pdf")
        );
    }

    /// X05-07: a source on another computer is never resolved to a path that would be looked at.
    #[test]
    fn network_image_sources_are_not_resolved() {
        assert!(network_path("\\\\host\\share\\a.png"));
        assert!(network_path("//host/share/a.png"));
        assert!(network_path("\\\\?\\UNC\\host\\s\\a.png"));
        assert!(!network_path("\\\\?\\C:\\x\\a.png"));
        assert!(!network_path("/Users/x/a.png"));
        assert!(!network_path(".assets/a.png"));
        let root = Path::new("/lib");
        assert_eq!(
            image_path_in(root, "file:////attacker.example/s/a.png"),
            None
        );
        assert_eq!(image_path_in(root, "\\\\attacker.example\\s\\a.png"), None);
    }

    /// C04-04: the key is a fixed hash of the path, the same in every build; data kept under the
    /// old key is taken over on open.
    #[test]
    fn library_key_is_stable_and_old_data_is_adopted() {
        let p = Path::new("/Users/x/Notes");
        assert_eq!(library_key(p), library_key(Path::new("/Users/x/Notes/")));
        assert_eq!(library_key(p).len(), 16);
        assert_ne!(library_key(p), library_key(Path::new("/Users/x/Notes 2")));
        let lib = Lib::new("key-adopt");
        crate::vfs::create_dir_all(&lib.0).unwrap();
        let old = parsed_cache_path(&lib.0, &legacy_library_key(&lib.0));
        crate::vfs::create_dir_all(old.parent().unwrap()).unwrap();
        crate::vfs::write(&old, b"{}").unwrap();
        drop(lib.open());
        assert!(!old.fs_exists(), "moved from the old name");
        assert!(parsed_cache_path(&lib.0, &library_key(&lib.0)).fs_exists());
    }

    /// C05-01: a library of this layout whose top holds the user's own `docs` folder and an
    /// `index.json` keeps them where they are on every open.
    #[test]
    fn user_files_named_like_the_old_layout_stay() {
        let lib = Lib::new("old-names");
        drop(lib.open());
        crate::vfs::create_dir_all(lib.0.join("docs")).unwrap();
        crate::vfs::write(lib.0.join("docs").join("mine.md"), "Mine.\n").unwrap();
        crate::vfs::write(lib.0.join("index.json"), "{\"mine\": true}").unwrap();
        drop(lib.open());
        assert!(lib.0.join("docs").join("mine.md").fs_is_file());
        assert!(lib.0.join("index.json").fs_is_file());
    }

    /// C04-11: a format marker that does not parse is not stamped over as a new library.
    #[test]
    fn a_damaged_format_marker_is_not_replaced() {
        let lib = Lib::new("damaged-marker");
        drop(lib.open());
        let marker = lib.0.join(INTERNAL).join("format.json");
        assert!(marker.fs_is_file());
        crate::vfs::write(&marker, b"{\"format\": 4, \"id\"").unwrap();
        let opened = Store::open_at(lib.0.clone());
        assert!(opened.is_err(), "refused");
        assert_eq!(
            crate::vfs::read(&marker).unwrap(),
            b"{\"format\": 4, \"id\"",
            "left as it was"
        );
    }

    /// C04-10: where the disk tells case apart, `Plan.md` retitled to 「plan」 beside another note
    /// `plan.md` is numbered; it never replaces the other note. (On a case-insensitive disk the pair
    /// cannot exist, and the test only checks a case-only retitle still renames.)
    #[test]
    fn case_only_retitle_beside_a_case_twin_keeps_the_twin() {
        let lib = Lib::new("case-twin");
        crate::vfs::create_dir_all(&lib.0).unwrap();
        crate::vfs::write(lib.0.join("Plan.md"), "Note A.\n").unwrap();
        let twin = !lib.0.join("plan.md").fs_exists();
        if twin {
            crate::vfs::write(lib.0.join("plan.md"), "Note B.\n").unwrap();
        }
        let mut s = lib.open();
        let a = id_of(&mut s, "Plan.md");
        let b = twin.then(|| id_of(&mut s, "plan.md"));
        s.rename(&a, "plan").unwrap();
        if let Some(b) = b {
            assert_eq!(
                crate::vfs::read_to_string(lib.0.join("plan.md")).unwrap(),
                "Note B.\n",
                "the other note is untouched"
            );
            assert_eq!(s.index[&b].rel, "plan.md");
            assert_eq!(
                s.index[&a].rel, "plan (2).md",
                "the renamed note is numbered"
            );
            assert!(
                crate::vfs::read_to_string(lib.0.join("plan (2).md"))
                    .unwrap()
                    .contains("Note A.")
            );
        } else {
            assert_eq!(
                s.index[&a].rel, "plan.md",
                "a change of case renames the file"
            );
        }
    }

    /// #358: renaming 「AAA (2)」 back to 「AAA」 once 「AAA」 is gone takes the
    /// name; while it is taken the number stays as it is. 「AAA 2」 from older
    /// versions counts as numbered too (D8).
    #[test]
    fn renaming_back_to_a_freed_name_takes_it() {
        let lib = Lib::new("rename-freed");
        let mut s = lib.open();
        // The exact names in the folder, whatever the disk does with case.
        let names = |s: &Store| -> Vec<String> {
            let mut v: Vec<String> = crate::vfs::read_dir(&s.top_dir)
                .unwrap()
                .filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| !n.starts_with('.'))
                .collect();
            v.sort();
            v
        };
        let file = |s: &Store, id: &str| s.index[id].rel.clone();
        // Folders.
        let a = s.create_folder("AAA", None).unwrap();
        let b = s.create_folder("AAA", None).unwrap();
        assert_eq!(file(&s, &b), "AAA (2)");
        s.rename(&b, "AAA").unwrap();
        assert_eq!(
            file(&s, &b),
            "AAA (2)",
            "taken: the number stays, not 「AAA (3)」"
        );
        s.rename(&b, "AAA (2)").unwrap();
        assert_eq!(file(&s, &b), "AAA (2)", "unchanged");
        s.delete(&a, None).unwrap();
        s.rename(&b, "AAA").unwrap();
        assert_eq!(file(&s, &b), "AAA");
        assert_eq!(names(&s), ["AAA"]);
        s.rename(&b, "aaa").unwrap();
        assert_eq!(file(&s, &b), "aaa");
        assert_eq!(names(&s), ["aaa"], "a change of case renames the folder");
        // 「AAA 3」 next to a taken 「AAA」 and a free 「AAA (2)」 is not renumbered.
        let c = s.create_folder("AAA", None).unwrap();
        let d = s.create_folder("AAA 3", None).unwrap();
        assert_eq!(file(&s, &c), "AAA (2)");
        s.delete(&c, None).unwrap();
        s.rename(&d, "AAA").unwrap();
        assert_eq!(file(&s, &d), "AAA 3");
        s.delete(&b, None).unwrap();
        s.delete(&d, None).unwrap();
        // Documents, renamed from the list; 「BBB 2」 is numbered the old way.
        let e = s.create_from(&doc("BBB")).unwrap();
        let f = s.create_from(&doc("BBB 2")).unwrap();
        s.rename(&f, "BBB").unwrap();
        assert_eq!(file(&s, &f), "BBB 2.xml", "taken: the number stays");
        s.rename(&f, "BBB 2").unwrap();
        assert_eq!(file(&s, &f), "BBB 2.xml");
        s.delete(&e, None).unwrap();
        s.rename(&f, "BBB").unwrap();
        assert_eq!(file(&s, &f), "BBB.xml");
        s.rename(&f, "bbb").unwrap();
        assert_eq!(names(&s), ["bbb.xml"], "a change of case renames the file");
        // …and typed in the editor; a save of the same title leaves the number alone.
        let g = s.create_from(&doc("CCC")).unwrap();
        let h = s.create_from(&doc("CCC")).unwrap();
        assert_eq!(file(&s, &h), "CCC (2).xml");
        s.list();
        s.delete(&g, None).unwrap();
        s.save(&h, &doc("CCC")).unwrap();
        assert_eq!(file(&s, &h), "CCC (2).xml", "the title did not change");
        s.save(&h, &doc("CCC 2")).unwrap();
        s.list();
        s.save(&h, &doc("CCC")).unwrap();
        assert_eq!(file(&s, &h), "CCC.xml");
        assert!(
            s.abs("CCC.xml").fs_is_file()
                && !s.abs("CCC 2.xml").fs_exists()
                && !s.abs("CCC (2).xml").fs_exists()
        );
    }

    /// A name that is its title (Markdown, folders) keeps its number when moved
    /// or restored: 「报告 (2).md」 is often just what the file is called.
    #[test]
    fn titles_that_look_numbered_survive_moves() {
        let lib = Lib::new("move-numbered");
        let mut s = lib.open();
        crate::vfs::write(lib.0.join("报告 (2).md"), "x\n").unwrap();
        crate::vfs::write(lib.0.join("第 2.md"), "x\n").unwrap();
        crate::vfs::create_dir_all(lib.0.join("照片 (2)")).unwrap();
        crate::vfs::write(lib.0.join("照片 (2)/说明.xml"), "<title>说明</title>\n").unwrap();
        let f = s.create_folder("夹", None).unwrap();
        let list = s.list();
        let ids: Vec<String> = list
            .iter()
            .filter(|e| e.meta.markdown || e.title == "照片 (2)")
            .map(|e| e.id.clone())
            .collect();
        for id in &ids {
            s.move_in_tree(id, Some(&f), None).unwrap();
        }
        let rels = |s: &mut Store| {
            let mut r: Vec<String> = s
                .list()
                .into_iter()
                .filter(|e| ids.contains(&e.id))
                .map(|e| e.meta.rel)
                .collect();
            r.sort();
            r
        };
        assert_eq!(
            rels(&mut s),
            ["夹/报告 (2).md", "夹/照片 (2)", "夹/第 2.md"]
        );
        let md = ids
            .iter()
            .find(|id| s.index[*id].rel == "夹/报告 (2).md")
            .unwrap()
            .clone();
        s.delete(&md, None).unwrap();
        s.restore(&md).unwrap();
        assert_eq!(s.index[&md].rel, "夹/报告 (2).md");
    }

    /// D8: a 「 2」 an older version gave a clash keeps its name; new clashes get 「 (2)」.
    #[test]
    fn old_numbered_names_stay() {
        let lib = Lib::new("old-numbered");
        let mut s = lib.open();
        crate::vfs::write(lib.0.join("周报.xml"), "<title>周报</title>\n").unwrap();
        crate::vfs::write(lib.0.join("周报 2.xml"), "<title>周报</title>\n").unwrap();
        let old = s
            .list()
            .into_iter()
            .find(|e| e.meta.rel == "周报 2.xml")
            .unwrap()
            .id;
        s.save(&old, &doc("周报")).unwrap();
        s.list();
        assert_eq!(
            s.index[&old].rel, "周报 2.xml",
            "fits its title, not renamed"
        );
        let new = s.create_from(&doc("周报")).unwrap();
        assert_eq!(s.index[&new].rel, "周报 (2).xml");
        let third = s.create_from(&doc("周报")).unwrap();
        assert_eq!(s.index[&third].rel, "周报 (3).xml");
    }

    /// 新建子文档 (#357): the page goes into a folder of its name, as its 正文,
    /// in its place; links to it and out of it follow; undo and redo replay it.
    #[test]
    fn child_pages_live_in_a_folder_of_the_pages_name() {
        let lib = Lib::new("subdoc");
        let mut s = lib.open();
        let other = s.create_from(&doc("其他")).unwrap();
        let plan = s
            .create_from(&linking("方案", &[(&other, "其他")]))
            .unwrap();
        s.save(&other, &linking("其他", &[(&plan, "方案")]))
            .unwrap();
        let journal = s.track_file_changes();
        let child = s.create_child(&plan, &doc("子页"), false).unwrap();
        assert_eq!(
            journal.take().len(),
            3,
            "the folder, the page's move and the new page"
        );
        assert!(
            s.abs("方案/方案.xml").fs_is_file()
                && s.abs("方案/子页.xml").fs_is_file()
                && !s.abs("方案.xml").fs_exists()
        );
        assert!(
            crate::vfs::read_to_string(s.abs("其他.xml"))
                .unwrap()
                .contains("href=\"方案/方案.xml\"")
        );
        assert!(
            crate::vfs::read_to_string(s.abs("方案/方案.xml"))
                .unwrap()
                .contains("href=\"../其他.xml\"")
        );
        let folder = s
            .folder_of_note(&plan)
            .expect("the page is its folder's 正文");
        assert_eq!(s.note_of(&folder).as_deref(), Some(plan.as_str()));
        assert_eq!(s.index[&child].parent.as_deref(), Some(folder.as_str()));
        let list = s.list();
        let f = list.iter().find(|e| e.id == folder).unwrap();
        assert_eq!(
            (f.note.as_deref(), f.title.as_str()),
            (Some(plan.as_str()), "方案")
        );
        assert!(
            list.iter()
                .filter(|e| e.id != folder)
                .all(|e| e.note.is_none())
        );
        // The page is first inside, the new one last.
        let mut inside: Vec<&Entry> = list
            .iter()
            .filter(|e| e.meta.parent.as_deref() == Some(folder.as_str()))
            .collect();
        inside.sort_by_key(|e| (e.meta.place(), e.id.clone()));
        assert_eq!(
            inside.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(),
            [plan.as_str(), child.as_str()]
        );
        // A second one goes straight into the folder, under the page or the folder alike.
        let second = s.create_child(&plan, &doc("子页二"), false).unwrap();
        let third = s.create_child(&folder, &doc("子页三"), false).unwrap();
        assert!(s.abs("方案/子页二.xml").fs_is_file() && s.abs("方案/子页三.xml").fs_is_file());
        // Deeper: a child page gets children of its own.
        let grandchild = s.create_child(&child, &doc("孙页"), false).unwrap();
        assert!(
            s.abs("方案/子页/子页.xml").fs_is_file() && s.abs("方案/子页/孙页.xml").fs_is_file()
        );
        assert!(
            s.folder_of_note(&child).is_some()
                && s.index[&grandchild].parent == s.folder_of_note(&child)
        );
        assert_eq!(s.index[&second].parent, s.index[&third].parent);
        // Undo and redo.
        let lone = s.create_from(&doc("单页")).unwrap();
        let journal = s.track_file_changes();
        let kid = s.create_child(&lone, &doc("新页"), false).unwrap();
        let changes = journal.take();
        assert!(s.abs("单页/单页.xml").fs_is_file());
        s.apply_file_history(&changes, false).unwrap();
        assert!(
            s.abs("单页.xml").fs_is_file()
                && !s.abs("单页").fs_exists()
                && !s.index.contains_key(&kid)
        );
        assert!(s.index[&lone].parent.is_none() && s.folder_of_note(&lone).is_none());
        s.apply_file_history(&changes, true).unwrap();
        assert!(
            s.abs("单页/单页.xml").fs_is_file()
                && s.abs("单页/新页.xml").fs_is_file()
                && !s.abs("单页.xml").fs_exists()
        );
        assert!(s.folder_of_note(&lone).is_some());
    }

    /// A page that gets its first child stays where it was among its
    /// siblings: by its last change, or by the place it was given by hand.
    #[test]
    fn a_page_keeps_its_place_when_it_gets_children() {
        let lib = Lib::new("subdoc-place");
        let mut s = lib.open();
        let old = s.create_from(&doc("旧")).unwrap();
        let mid = s.create_from(&doc("中")).unwrap();
        let new = s.create_from(&doc("新")).unwrap();
        for (id, t) in [(&old, 100), (&mid, 200), (&new, 300)] {
            s.index.get_mut(id).unwrap().created = t;
        }
        s.save_index().unwrap();
        let order = |s: &mut Store| {
            let list = s.list();
            let mut top: Vec<&Entry> = list.iter().filter(|e| e.meta.parent.is_none()).collect();
            top.sort_by(|a, b| (a.meta.place(), &a.id).cmp(&(b.meta.place(), &b.id)));
            top.iter().map(|e| e.title.clone()).collect::<Vec<_>>()
        };
        assert_eq!(order(&mut s), ["新", "中", "旧"]);
        s.create_child(&mid, &doc("子"), false).unwrap();
        assert_eq!(
            order(&mut s),
            ["新", "中", "旧"],
            "by the day made, the folder takes the page's"
        );
        // Placed by hand: the folder takes the page's position.
        s.move_in_tree(&old, None, Some(&new)).unwrap();
        assert_eq!(order(&mut s), ["旧", "新", "中"]);
        s.create_child(&old, &doc("子"), false).unwrap();
        assert_eq!(
            order(&mut s),
            ["旧", "新", "中"],
            "a hand-placed page keeps its position"
        );
    }

    /// Undoing 新建子文档 restores the page's place and its links.
    #[test]
    fn undoing_a_child_page_puts_links_back() {
        let lib = Lib::new("subdoc-undo");
        let mut s = lib.open();
        let other = s.create_from(&doc("其他")).unwrap();
        let plan = s.create_from(&doc("方案")).unwrap();
        s.save(&other, &linking("其他", &[(&plan, "方案")]))
            .unwrap();
        let journal = s.track_file_changes();
        s.create_child(&plan, &doc("子页"), false).unwrap();
        let changes = journal.take();
        s.apply_file_history(&changes, false).unwrap();
        assert!(s.abs("方案.xml").fs_is_file() && !s.abs("方案").fs_exists());
        assert!(
            crate::vfs::read_to_string(s.abs("其他.xml"))
                .unwrap()
                .contains("href=\"方案.xml\"")
        );
        // Only documents get children: not folders without a 正文.
        let f = s.create_folder("夹", None).unwrap();
        assert!(!s.can_have_children(&f) && s.create_child(&f, &doc("x"), false).is_err());
        // Nor a Markdown file: it stays where it is, no folder is made.
        let md = s.create_markdown(&doc("笔记"), "").unwrap();
        assert!(!s.can_have_children(&md) && s.create_child(&md, &doc("x"), false).is_err());
        assert!(
            s.abs("笔记.md").fs_is_file()
                && !s.abs("笔记").fs_exists()
                && s.folder_of_note(&md).is_none()
        );
    }

    /// Renaming a page with children renames its folder and its file
    /// together, either way round, and a numbered name goes back (#358 aside).
    #[test]
    fn a_page_with_children_keeps_one_name() {
        let lib = Lib::new("subdoc-rename");
        let mut s = lib.open();
        let plan = s.create_from(&doc("方案")).unwrap();
        let child = s.create_child(&plan, &doc("子页"), false).unwrap();
        let folder = s.folder_of_note(&plan).unwrap();
        let ref_ = s
            .create_from(&linking("引用", &[(&child, "子页"), (&plan, "方案")]))
            .unwrap();
        // From the editor: the title is saved.
        s.save(&plan, &doc("计划")).unwrap();
        assert!(
            s.abs("计划/计划.xml").fs_is_file()
                && s.abs("计划/子页.xml").fs_is_file()
                && !s.abs("方案").fs_exists()
        );
        assert_eq!(s.folder_of_note(&plan).as_deref(), Some(folder.as_str()));
        let text = crate::vfs::read_to_string(s.path(&ref_)).unwrap();
        assert!(
            text.contains("href=\"计划/子页.xml\"") && text.contains("href=\"计划/计划.xml\""),
            "{text}"
        );
        // From the sidebar, on the folder or on the page.
        s.rename(&folder, "大计").unwrap();
        assert!(s.abs("大计/大计.xml").fs_is_file());
        assert_eq!(s.load(&plan).unwrap().title.text, "大计");
        let journal = s.track_file_changes();
        s.rename(&plan, "方略").unwrap();
        let changes = journal.take();
        assert!(s.abs("方略/方略.xml").fs_is_file());
        s.apply_file_history(&changes, false).unwrap();
        assert!(s.abs("大计/大计.xml").fs_is_file() && !s.abs("方略").fs_exists());
        assert_eq!(s.note_of(&folder).as_deref(), Some(plan.as_str()));
        // A taken name is numbered, and comes back when it is free again.
        let clash = s.create_folder("甲", None).unwrap();
        s.rename(&plan, "甲").unwrap();
        assert!(s.abs("甲 (2)/甲 (2).xml").fs_is_file());
        s.delete(&clash, None).unwrap();
        s.rename(&plan, "乙").unwrap();
        s.rename(&plan, "甲").unwrap();
        assert!(s.abs("甲/甲.xml").fs_is_file(), "back to the plain name");
        // A child page holding the new name inside makes way.
        let _kid = s.create_child(&plan, &doc("丙"), false).unwrap();
        s.rename(&plan, "丙").unwrap();
        assert!(s.abs("丙/丙.xml").fs_is_file() && s.abs("丙/丙 (2).xml").fs_is_file());
        assert_eq!(s.note_of(&folder).as_deref(), Some(plan.as_str()));
    }

    /// Moving or deleting a page with children takes its folder along; its
    /// last child going leaves the folder as it is (it still reads as the page).
    #[test]
    fn a_page_with_children_moves_and_goes_whole() {
        let lib = Lib::new("subdoc-move");
        let mut s = lib.open();
        let plan = s.create_from(&doc("方案")).unwrap();
        let child = s.create_child(&plan, &doc("子页"), false).unwrap();
        let folder = s.folder_of_note(&plan).unwrap();
        let dest = s.create_folder("归档", None).unwrap();
        s.set_parent(&folder, Some(&dest)).unwrap();
        assert!(
            s.abs("归档/方案/方案.xml").fs_is_file() && s.abs("归档/方案/子页.xml").fs_is_file()
        );
        assert_eq!(s.note_of(&folder).as_deref(), Some(plan.as_str()));
        // The last child moved out: the folder stays, still the page's.
        s.set_parent(&child, Some(&dest)).unwrap();
        assert!(s.abs("归档/方案/方案.xml").fs_is_file() && s.abs("归档/子页.xml").fs_is_file());
        assert_eq!(s.note_of(&folder).as_deref(), Some(plan.as_str()));
        s.delete(&folder, None).unwrap();
        assert!(!s.abs("归档/方案").fs_exists());
        s.list();
        assert!(!s.index.contains_key(&plan));
    }

    /// A library v0.1.11 moved to real folders reads its old child pages as
    /// child pages again. A hand-made `X/X.md` does not make `X` a page: it
    /// is a plain Markdown file in a plain folder.
    #[test]
    fn migrated_pages_have_children_markdown_ones_do_not() {
        let lib = Lib::new("subdoc-migrated");
        let mut old = Old::new(&lib, 1);
        let p = old.doc("父", Meta::default());
        let a = old.doc(
            "子一",
            Meta {
                parent: Some(p.clone()),
                created: 100,
                ..Default::default()
            },
        );
        old.write();
        let mut s = lib.migrated();
        let list = s.list();
        let folder = list
            .iter()
            .find(|e| e.note.as_deref() == Some(p.as_str()))
            .expect("父 is its folder's 正文");
        assert_eq!(folder.title, "父");
        assert_eq!(s.index[&a].parent.as_deref(), Some(folder.id.as_str()));
        crate::vfs::create_dir_all(lib.0.join("手写")).unwrap();
        crate::vfs::write(lib.0.join("手写/手写.md"), "# 手写\n").unwrap();
        crate::vfs::write(lib.0.join("手写/别的.md"), "x\n").unwrap();
        // Beside an XML 正文 of the same name, the Markdown one is a child page.
        crate::vfs::create_dir_all(lib.0.join("双")).unwrap();
        crate::vfs::write(lib.0.join("双/双.md"), "x\n").unwrap();
        crate::vfs::write(lib.0.join("双/双.xml"), docxml::serialize(&doc("双"))).unwrap();
        let list = s.list();
        let by_rel = |rel: &str| list.iter().find(|e| e.meta.rel == rel).unwrap();
        let (hand, md) = (by_rel("手写"), by_rel("手写/手写.md"));
        assert!(hand.note.is_none() && hand.meta.folder.is_some() && hand.title == "手写");
        assert_eq!(md.meta.parent.as_deref(), Some(hand.id.as_str()));
        assert!(
            s.folder_of_note(&md.id).is_none()
                && s.note_of(&hand.id).is_none()
                && !s.can_have_children(&hand.id)
        );
        assert_eq!(
            by_rel("手写/别的.md").meta.parent.as_deref(),
            Some(hand.id.as_str())
        );
        assert_eq!(
            by_rel("双").note.as_deref(),
            Some(by_rel("双/双.xml").id.as_str())
        );
        assert_eq!(
            by_rel("双/双.md").meta.parent.as_deref(),
            Some(by_rel("双").id.as_str())
        );
        assert!(s.folder_of_note(&by_rel("双/双.md").id).is_none());
    }

    /// What is done in the Finder shows: new folders and files, removed ones,
    /// iCloud files not downloaded yet. Deleting `.delu/library/` loses only the
    /// attached information: notes, folders and links are all in the files.
    #[test]
    fn the_disk_is_the_library() {
        let lib = Lib::new("disk");
        let mut s = lib.open();
        let a = s.create_from(&doc("甲")).unwrap();
        let f = s.create_folder("夹", None).unwrap();
        let b = s.create_from(&linking("乙", &[(&a, "甲")])).unwrap();
        s.set_parent(&b, Some(&f)).unwrap();
        s.set_pinned(&a, true).unwrap();
        crate::vfs::create_dir_all(lib.0.join("外部/更深")).unwrap();
        crate::vfs::write(lib.0.join("外部/更深/新.md"), "从访达放进来\n").unwrap();
        crate::vfs::write(lib.0.join("外部/.隐藏.md"), "x").unwrap();
        crate::vfs::write(lib.0.join("外部/.云端.xml.icloud"), "").unwrap();
        crate::vfs::write(lib.0.join("外部/图.png"), "").unwrap();
        let list = s.list();
        let new = list
            .iter()
            .find(|e| e.title == "新")
            .expect("a file from the Finder");
        assert!(new.meta.markdown);
        assert_eq!(folders_of(&list, &new.id), ["外部", "更深"]);
        let cloud = list
            .iter()
            .find(|e| e.title == "云端")
            .expect("an iCloud placeholder is listed");
        assert!(
            s.load(&cloud.id)
                .unwrap_err()
                .to_string()
                .contains("iCloud")
        );
        assert_eq!(
            list.len(),
            7,
            "{:?}",
            list.iter().map(|e| &e.title).collect::<Vec<_>>()
        );
        let new_id = new.id.clone();
        assert_eq!(
            s.list().iter().find(|e| e.title == "新").unwrap().id,
            new_id,
            "ids stay"
        );
        crate::vfs::remove_dir_all(lib.0.join("外部")).unwrap();
        assert_eq!(s.list().len(), 3);
        drop(s);
        crate::vfs::remove_dir_all(lib.0.join(".delu/library")).unwrap();
        let mut s = lib.open();
        let list = s.list();
        assert_eq!(list.len(), 3);
        let a2 = list.iter().find(|e| e.title == "甲").unwrap();
        let b2 = list.iter().find(|e| e.title == "乙").unwrap();
        assert!(
            !a2.meta.pinned,
            "attached information is lost, nothing else"
        );
        assert_eq!(folders_of(&list, &b2.id), ["夹"]);
        assert_eq!(targets(b2), std::slice::from_ref(&a2.id));
    }

    /// Markdown by any name 打开文件… takes (`.markdown`, `.mdown`, `.MD`)
    /// shows too, and keeps its extension when the title renames it.
    #[test]
    fn markdown_by_any_extension() {
        let lib = Lib::new("exts");
        let mut s = lib.open();
        for name in [
            "夹/长.markdown",
            "短.mdown",
            "大写.MD",
            "文.XML.txt",
            "无名/.markdown",
        ] {
            std::fs::create_dir_all(lib.0.join(name).parent().unwrap()).unwrap();
            std::fs::write(lib.0.join(name), "# x\n").unwrap();
        }
        std::fs::write(lib.0.join(".云端.markdown.icloud"), "").unwrap();
        let list = s.list();
        let mut titles: Vec<_> = list
            .iter()
            .filter(|e| e.meta.folder.is_none())
            .map(|e| (e.title.as_str(), e.meta.markdown))
            .collect();
        titles.sort();
        assert_eq!(
            titles,
            [("云端", true), ("大写", true), ("短", true), ("长", true)]
        );
        let long = list.iter().find(|e| e.title == "长").unwrap().id.clone();
        assert_eq!(folders_of(&list, &long), ["夹"]);
        s.rename(&long, "更长").unwrap();
        assert!(lib.0.join("夹/更长.markdown").is_file() && !lib.0.join("夹/长.markdown").exists());
        let upper = list.iter().find(|e| e.title == "大写").unwrap().id.clone();
        s.rename(&upper, "小写").unwrap();
        let names: Vec<String> = std::fs::read_dir(&lib.0)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(names.iter().any(|n| n == "小写.MD"), "{names:?}");
    }

    /// A folder deleted first takes what is in it along; deleting those
    /// afterwards (as the window does) changes nothing; restoring brings the
    /// folder back with everything, and undo puts it all back too.
    #[test]
    fn folders_go_to_the_trash_whole() {
        let lib = Lib::new("trash-folder");
        let mut s = lib.open();
        let f = s.create_folder("夹", None).unwrap();
        let g = s.create_folder("里", Some(&f)).unwrap();
        let a = s.create_from(&doc("甲")).unwrap();
        s.set_parent(&a, Some(&g)).unwrap();
        crate::vfs::write(lib.0.join("夹/里/附件.pdf"), b"pdf").unwrap();
        let journal = s.track_file_changes();
        s.delete(&f, None).unwrap();
        s.delete(&g, Some(&f)).unwrap();
        s.delete(&a, Some(&f)).unwrap();
        let changes = journal.take();
        assert_eq!(changes.len(), 3);
        assert!(!lib.0.join("夹").fs_exists());
        assert!(s.list().is_empty());
        assert_eq!(s.list_trash().len(), 1);
        s.restore(&f).unwrap();
        assert!(s.abs("夹/里/甲.xml").fs_is_file() && s.abs("夹/里/附件.pdf").fs_is_file());
        let list = s.list();
        assert_eq!(folders_of(&list, &a), ["夹", "里"]);
        s.delete(&f, None).unwrap();
        s.apply_file_history(&changes, false).unwrap();
        assert!(s.abs("夹/里/甲.xml").fs_is_file() && s.abs("夹/里/附件.pdf").fs_is_file());
        assert_eq!(s.list().len(), 3);
    }

    /// Until the user agrees, the old layout opens as it is and is written as
    /// older builds expect; the move afterwards takes along what was done.
    #[test]
    fn the_old_layout_keeps_working_until_the_move() {
        let lib = Lib::new("flat");
        let mut old = Old::new(&lib, 2);
        let f = old.folder("夹", None);
        let a = old.doc(
            "甲",
            Meta {
                parent: Some(f.clone()),
                ..Default::default()
            },
        );
        old.write();
        let mut s = lib.open();
        assert!(s.flat);
        let b = s.create_from(&linking("乙", &[(&a, "甲")])).unwrap();
        assert!(lib.0.join("docs").join(format!("{b}.xml")).fs_is_file());
        assert!(
            crate::vfs::read_to_string(lib.0.join("docs").join(format!("{b}.xml")))
                .unwrap()
                .contains(&format!("doc-id=\"{a}\""))
        );
        let g = s.create_folder("新夹", None).unwrap();
        s.set_parent(&b, Some(&g)).unwrap();
        s.rename(&g, "改名夹").unwrap();
        let md = s.create_markdown(&doc("记"), "").unwrap();
        assert!(lib.0.join("docs").join(format!("{md}.md")).fs_is_file());
        s.delete(&a, None).unwrap();
        assert!(lib.0.join("trash").join(format!("{a}.xml")).fs_is_file());
        s.restore(&a).unwrap();
        s.set_pinned(&a, true).unwrap();
        s.touch(&a);
        s.flush_view_state().unwrap();
        let mut st = s.settings();
        st.window_size = Some([1., 2.]);
        s.save_settings(&st).unwrap();
        let list = s.list();
        assert_eq!(list.len(), 5);
        assert_eq!(folders_of(&list, &b), ["改名夹"]);
        assert!(
            !lib.0.join(".delu/library").fs_exists() && !lib.0.join("改名夹").fs_exists(),
            "nothing of the new layout yet"
        );
        let index: HashMap<String, Meta> =
            serde_json::from_slice(&crate::vfs::read(lib.0.join("index.json")).unwrap()).unwrap();
        assert!(index[&a].pinned && index[&a].opened > 0 && index[&md].markdown);
        assert_eq!(
            serde_json::from_slice::<FormatMarker>(
                &crate::vfs::read(lib.0.join("format.json")).unwrap()
            )
            .unwrap()
            .format,
            3
        );
        drop(s);
        let report = Store::migrate(&lib.0).unwrap();
        assert_eq!((report.docs, report.folders), (3, 2));
        let mut s = lib.open();
        assert!(!s.flat);
        let list = s.list();
        assert_eq!(folders_of(&list, &b), ["改名夹"]);
        assert!(
            s.abs("改名夹/乙.xml").fs_is_file()
                && s.abs("夹/甲.xml").fs_is_file()
                && s.abs("记.md").fs_is_file()
        );
        assert!(
            crate::vfs::read_to_string(s.abs("改名夹/乙.xml"))
                .unwrap()
                .contains("href=\"../夹/甲.xml\"")
        );
        assert!(list.iter().find(|e| e.id == a).unwrap().meta.pinned);
        assert_eq!(s.settings().window_size, Some([1., 2.]));
    }

    /// Pasted images and attachments kept their absolute path in `assets/`;
    /// after the move to real folders (`.assets/`), or after the library
    /// itself moved, they are found where they are now (#213). Nothing
    /// outside the library's images folder is reached that way.
    #[test]
    fn absolute_asset_paths_survive_the_move() {
        use crate::model::{Block, BlockKind, FileBlock, FileView, RichText};
        let lib = Lib::new("absolute-assets");
        let mut old = Old::new(&lib, 3);
        let abs = |rel: &str| lib.0.join(rel).to_string_lossy().into_owned();
        let image = |src: String| {
            Block::new(
                BlockKind::Image {
                    src_kind: "src".into(),
                    src,
                    width: None,
                    height: None,
                    caption: None,
                    crop: None,
                },
                RichText::default(),
            )
        };
        let moved = crate::test_dir::test_dir("delu-elsewhere")
            .join("elsewhere/Delupad/assets/p.png")
            .to_string_lossy()
            .into_owned();
        let d = Document {
            title: RichText::plain("图"),
            blocks: vec![
                image(abs("assets/p.png")),
                Block::new(
                    BlockKind::File(FileBlock {
                        src_kind: "path".into(),
                        src: abs("assets/files/1234/报告.pdf"),
                        name: "报告.pdf".into(),
                        view: FileView::Card,
                    }),
                    RichText::default(),
                ),
                image(moved.clone()),
                image(abs("assets/gone.png")),
                // Only through `.assets/x/` once moved: the fallback must not follow it.
                image(
                    crate::test_dir::test_dir("delu-elsewhere")
                        .join("elsewhere/Delupad/assets/x/../../secret.png")
                        .to_string_lossy()
                        .into_owned(),
                ),
            ],
            ..Default::default()
        };
        let id = old.put(&d, Meta::default());
        old.write();
        crate::vfs::create_dir_all(lib.0.join("assets/files/1234")).unwrap();
        crate::vfs::write(lib.0.join("assets/p.png"), b"png").unwrap();
        crate::vfs::write(lib.0.join("assets/files/1234/报告.pdf"), b"pdf").unwrap();
        crate::vfs::write(lib.0.join("secret.png"), b"s").unwrap();
        let s = lib.migrated();
        assert!(!lib.0.join("assets").fs_exists());
        crate::vfs::create_dir_all(lib.0.join(".assets/x")).unwrap();
        let srcs = s.load(&id).unwrap().asset_sources();
        let found: Vec<Option<PathBuf>> = srcs
            .iter()
            .map(|src| image_path_in(&lib.0, src).filter(|p| p.fs_is_file()))
            .collect();
        assert_eq!(
            found,
            [
                Some(lib.0.join(".assets/p.png")),
                Some(lib.0.join(".assets/files/1234/报告.pdf")),
                Some(lib.0.join(".assets/p.png")),
                None,
                None
            ]
        );
        assert!(
            export_path_in(&lib.0, &srcs[0]).is_some()
                && export_path_in(&lib.0, &srcs[1]).is_some()
        );
        assert!(
            export_path_in(&lib.0, &srcs[3]).is_none()
                && export_path_in(&lib.0, &srcs[4]).is_none()
        );
        // A path that still exists is used as it is.
        crate::vfs::write(lib.0.join("here.png"), b"h").unwrap();
        assert_eq!(
            image_path_in(&lib.0, &abs("here.png")),
            Some(lib.0.join("here.png"))
        );
    }

    /// 恢复到迁移前: the backup comes back as it was, what the new layout
    /// held is set aside, and the library is not moved again without asking.
    /// Pruning keeps a backup 30 days and three launches.
    #[test]
    fn going_back_to_the_old_layout() {
        let lib = Lib::new("restore-backup");
        let mut old = Old::new(&lib, 3);
        let f = old.folder("夹", None);
        let a = old.doc(
            "甲",
            Meta {
                parent: Some(f.clone()),
                ..Default::default()
            },
        );
        old.write();
        crate::vfs::create_dir_all(lib.0.join("assets")).unwrap();
        crate::vfs::write(lib.0.join("assets/p.png"), b"p").unwrap();
        crate::vfs::write(lib.0.join("preferences.json"), b"{\"old\":1}").unwrap();
        let original = crate::vfs::read(lib.0.join("docs").join(format!("{a}.xml"))).unwrap();
        let mut s = lib.migrated();
        // Edits are told from the move by modification time; some file
        // systems stamp a little behind the clock, so leave a gap.
        std::thread::sleep(std::time::Duration::from_millis(50));
        s.save(&a, &doc("甲改")).unwrap();
        s.create_from(&doc("新的")).unwrap();
        crate::vfs::write(lib.0.join(".delu/library/preferences.json"), b"{\"new\":1}").unwrap();
        drop(s);
        // Pruning: not before both 30 days and three launches.
        let info = lib
            .0
            .join(".delu/library")
            .join(migrate::BACKUP)
            .with_extension("json");
        for _ in 0..5 {
            Store::prune_backups(&lib.0);
        }
        assert!(Store::backup_dir(&lib.0).is_some());
        let report = Store::restore_backup(&lib.0).unwrap();
        assert_eq!(report.changed, 2);
        assert!(
            report.kept.join("夹/甲改.xml").fs_is_file()
                && report.kept.join("新的.xml").fs_is_file()
        );
        assert_eq!(
            crate::vfs::read(lib.0.join("docs").join(format!("{a}.xml"))).unwrap(),
            original
        );
        assert!(lib.0.join("assets/p.png").fs_is_file() && !lib.0.join(".assets").fs_exists());
        assert_eq!(
            crate::vfs::read(lib.0.join("preferences.json")).unwrap(),
            b"{\"new\":1}"
        );
        assert!(
            !lib.0.join("夹").fs_exists() && !lib.0.join(".delu/library/format.json").fs_exists()
        );
        assert_eq!(
            Store::migration_state(&lib.0),
            MigrationState::NeedsConsent(ConsentReason::Restored)
        );
        let mut s = lib.open();
        assert!(s.flat);
        assert_eq!(s.load(&a).unwrap().title.text, "甲");
        assert_eq!(s.list().len(), 2);
        drop(s);
        // Moved again on consent, with a fresh backup.
        let report = Store::migrate(&lib.0).unwrap();
        assert_eq!(report.docs, 1);
        assert_eq!(Store::migration_state(&lib.0), MigrationState::NotNeeded);
        // An old backup is pruned after 30 days and three launches.
        crate::vfs::write(&info, b"{\"created\": 1, \"launches\": 0}").unwrap();
        for _ in 0..3 {
            Store::prune_backups(&lib.0);
        }
        assert!(Store::backup_dir(&lib.0).is_some());
        Store::prune_backups(&lib.0);
        assert!(Store::backup_dir(&lib.0).is_none() && !info.fs_exists());
    }

    #[test]
    fn synced_folders_are_recognised() {
        let home = dirs::home_dir().unwrap();
        assert_eq!(
            sync_of(&home.join("Library/Mobile Documents/com~apple~CloudDocs/Delupad")),
            SyncService::ICloud
        );
        assert_eq!(
            sync_of(&home.join("Library/CloudStorage/OneDrive-Personal/Delupad")),
            SyncService::Provider("OneDrive".into())
        );
        assert_eq!(
            sync_of(&crate::test_dir::test_dir("delu-elsewhere").join("x")),
            SyncService::Local
        );
        // An old library with a conflict copy left by syncing asks first.
        let lib = Lib::new("conflict");
        let mut old = Old::new(&lib, 3);
        old.doc("甲", Meta::default());
        old.write();
        crate::vfs::write(lib.0.join("index 2.json"), b"{}").unwrap();
        assert!(matches!(
            Store::migration_state(&lib.0),
            MigrationState::NeedsConsent(ConsentReason::OtherDevice(_))
        ));
    }

    /// A batch writes the documents where they go and the index once; in
    /// both layouts the result is what one write at a time gave.
    #[test]
    fn batches_write_the_index_once() {
        for flat in [false, true] {
            let lib = Lib::new("batch");
            if flat {
                Old::new(&lib, 3).write();
            }
            let mut s = lib.open();
            assert_eq!(s.flat, flat);
            let index = || {
                if flat {
                    crate::vfs::read_to_string(lib.0.join("index.json")).unwrap_or_default()
                } else {
                    lib.meta_text()
                }
            };
            let journal = s.track_file_changes();
            let (f, ids) = s
                .batch(|s| {
                    let f = s.create_folder("导入", None).unwrap();
                    let g = s.create_folder("子", Some(&f)).unwrap();
                    let mut ids = vec![];
                    for i in 0..5 {
                        ids.push(
                            s.create_markdown_in(&doc(&format!("笔记 {i}")), "", Some(&f))
                                .unwrap(),
                        );
                    }
                    ids.push(s.create_from_in(&doc("深处"), Some(&g)).unwrap());
                    // A failure midway leaves the rest of the batch alone.
                    assert!(s.create_from_in(&doc("无处"), Some("不存在")).is_err());
                    // Nothing reached the index yet.
                    assert!(!index().contains(&ids[0]));
                    assert_eq!(
                        s.batch(|s| s.create_markdown_in(&doc("嵌套"), "", Some(&f)).unwrap())
                            .map(|_| ())
                            .ok(),
                        Some(())
                    );
                    (f, ids)
                })
                .unwrap();
            assert!(index().contains(&ids[0]));
            if !flat {
                assert!(
                    lib.0.join("导入/笔记 4.md").fs_is_file()
                        && lib.0.join("导入/子/深处.xml").fs_is_file()
                );
            }
            assert_eq!(
                journal.take().iter().filter(|d| d.before.is_none()).count(),
                9
            );
            let mut again = lib.open();
            let list = again.list();
            assert_eq!(list.len(), 9);
            let kids: Vec<&Entry> = {
                let mut k: Vec<&Entry> = list
                    .iter()
                    .filter(|e| {
                        e.meta.parent.as_deref() == Some(f.as_str()) && e.meta.folder.is_none()
                    })
                    .collect();
                k.sort_by_key(|e| e.meta.order);
                k
            };
            let titles: Vec<&str> = kids.iter().map(|e| e.title.as_str()).collect();
            assert_eq!(
                titles,
                ["笔记 0", "笔记 1", "笔记 2", "笔记 3", "笔记 4", "嵌套"]
            );
            assert_eq!(folders_of(&list, &ids[5]), ["导入", "子"]);
        }
    }

    /// A batch cut short (the app quit or crashed) never leaves an index
    /// entry without its file: what was written is found on the next look.
    #[test]
    fn an_unfinished_batch_leaves_a_consistent_library() {
        for flat in [false, true] {
            let lib = Lib::new("batch-cut");
            if flat {
                Old::new(&lib, 3).write();
            }
            let mut s = lib.open();
            let kept = s.create_from(&doc("原有")).unwrap();
            let f = s.create_folder("夹", None).unwrap();
            s.begin_batch().unwrap();
            for i in 0..3 {
                s.create_from_in(&doc(&format!("新 {i}")), Some(&f))
                    .unwrap();
            }
            s.delete(&kept, None).unwrap();
            drop(s);
            let mut again = lib.open();
            let list = again.list();
            for e in &list {
                if e.meta.folder.is_none() {
                    assert!(again.path(&e.id).fs_is_file(), "{} has no file", e.title);
                }
            }
            let mut titles: Vec<&str> = list
                .iter()
                .filter(|e| e.meta.folder.is_none())
                .map(|e| e.title.as_str())
                .collect();
            titles.sort();
            assert_eq!(titles, ["新 0", "新 1", "新 2"]);
            assert_eq!(again.list_trash().len(), 1);
        }
    }

    /// Deleting a big folder in a batch: two index writes, one 回收站 row,
    /// and 恢复 brings it all back.
    #[test]
    fn a_folder_deleted_in_a_batch_comes_back_whole() {
        for flat in [false, true] {
            let lib = Lib::new("batch-trash");
            if flat {
                Old::new(&lib, 3).write();
            }
            let mut s = lib.open();
            let f = s.create_folder("夹", None).unwrap();
            let ids = s
                .batch(|s| {
                    (0..4)
                        .map(|i| {
                            s.create_from_in(&doc(&format!("文 {i}")), Some(&f))
                                .unwrap()
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap();
            let journal = s.track_file_changes();
            // As the window does it: the folder, then each page under it.
            s.batch(|s| {
                s.delete(&f, None).unwrap();
                for id in &ids {
                    s.delete(id, Some(&f)).unwrap();
                }
            })
            .unwrap();
            assert_eq!(journal.take().len(), 5);
            let mut again = lib.open();
            assert!(again.list().is_empty());
            assert_eq!(again.list_trash().len(), 1);
            again.restore(&f).unwrap();
            let list = again.list();
            assert_eq!(list.len(), 5);
            assert!(ids.iter().all(|id| folders_of(&list, id) == ["夹"]));
        }
    }

    /// 导入文件夹和删除大文件夹的耗时：
    /// `cargo test --release -p delu_doc import_speed -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn import_speed() {
        let notes = |s: &mut Store, f: &str, batch: bool| {
            let t = web_time::Instant::now();
            let run = |s: &mut Store| {
                for i in 0..120 {
                    let mut d = doc(&format!("笔记 {i}"));
                    d.blocks.push(crate::model::Block::text("正文"));
                    if batch {
                        s.create_markdown_in(&d, "", Some(f)).unwrap();
                    } else {
                        let id = s.create_markdown(&d, "").unwrap();
                        s.set_parent(&id, Some(f)).unwrap();
                    }
                }
            };
            if batch {
                s.batch(run).unwrap();
            } else {
                run(s);
            }
            t.elapsed()
        };
        for flat in [false, true] {
            let lib = Lib::new("import-speed");
            if flat {
                Old::new(&lib, 3).write();
            }
            let mut s = lib.open();
            assert_eq!(s.flat, flat);
            let a = s.create_folder("逐篇", None).unwrap();
            let b = s.create_folder("批量", None).unwrap();
            let slow = notes(&mut s, &a, false);
            let fast = notes(&mut s, &b, true);
            let t = web_time::Instant::now();
            s.batch(|s| s.delete(&b, None)).unwrap().unwrap();
            eprintln!(
                "flat {flat}: one by one {slow:?}, batch {fast:?}, delete {:?}",
                t.elapsed()
            );
        }
        // What 导入文件夹 does, from Markdown files on disk to the list shown.
        let src = Lib::new("import-src");
        crate::vfs::create_dir_all(src.0.join("子")).unwrap();
        for i in 0..120 {
            let body = format!(
                "---\ntags: [a]\n---\n# 笔记 {i}\n\n{}\n\n- 一\n- 二\n\n```rust\nfn main() {{}}\n```\n",
                "一段正文，带 **加粗** 和 [链接](https://example.com)。".repeat(20)
            );
            crate::vfs::write(
                src.0.join(if i % 3 == 0 {
                    format!("子/笔记 {i}.md")
                } else {
                    format!("笔记 {i}.md")
                }),
                body,
            )
            .unwrap();
        }
        let lib = Lib::new("import-real");
        let mut s = lib.open();
        let t = web_time::Instant::now();
        s.batch(|s| {
            let top = s.create_folder("导入", None).unwrap();
            let sub = s.create_folder("子", Some(&top)).unwrap();
            for (dir, parent) in [(src.0.clone(), &top), (src.0.join("子"), &sub)] {
                for e in crate::vfs::read_dir(dir)
                    .unwrap()
                    .flatten()
                    .filter(|e| e.path().fs_is_file())
                {
                    let p = e.path();
                    let text =
                        String::from_utf8_lossy(&read_bounded(&p, 1 << 24).unwrap()).into_owned();
                    let stem = p.file_stem().unwrap().to_string_lossy().into_owned();
                    let d = crate::markdown::parse_file(&text, &stem, p.parent());
                    s.create_markdown_in(&d, crate::markdown::front_matter(&text).0, Some(parent))
                        .unwrap();
                }
            }
        })
        .unwrap();
        let n = s.list().len();
        eprintln!("导入文件夹 ({n} entries, list included): {:?}", t.elapsed());
    }

    /// 设置 › 文档库 › 未使用资源 (#237): an asset file named `name`.
    fn asset(lib: &Lib, name: &str) -> PathBuf {
        let dir = Store::assets_in(&lib.0);
        crate::vfs::create_dir_all(&dir).unwrap();
        crate::vfs::write(dir.join(name), b"png").unwrap();
        dir.join(name)
    }

    /// Today's folder of what a sweep set aside.
    fn removed(gone: &Path) -> PathBuf {
        let (y, m, d, ..) = crate::time::civil(now());
        gone.join(format!("{y:04}-{m:02}-{d:02}"))
    }

    /// A page's file, body verbatim; folders made as needed.
    fn page_at(lib: &Lib, rel: &str, body: &str) {
        let p = lib.0.join(rel);
        crate::vfs::create_dir_all(p.parent().unwrap()).unwrap();
        crate::vfs::write(&p, body).unwrap();
    }

    /// Released versions could save a note's picture in another library than the note's, which
    /// then names it by a path through this one.
    #[test]
    fn unused_assets_keep_what_a_note_of_another_library_points_to() {
        let root = crate::test_dir::test_dir("fdl-test-sweep-across");
        let (mine, theirs) = (Lib(root.join("Mine")), Lib(root.join("Theirs")));
        for name in ["up a.png", "trashed.png", "spare.png"] {
            asset(&mine, name);
        }
        let whole = asset(&mine, "whole.png");
        page_at(&theirs, "up.md", "![](../Mine/.assets/up%20a.png)");
        page_at(
            &theirs,
            "sub/whole.md",
            &format!("![]({})", whole.display()),
        );
        page_at(
            &theirs,
            ".delu/library/trash/old.md",
            "![](../../../../Mine/.assets/trashed.png)",
        );
        // The other library's own file of the same name is no use of this one.
        page_at(&theirs, "own.md", "![](.assets/spare.png)");
        let spare = |others| -> Vec<String> {
            Store::unused_assets_at(mine.0.clone(), vec![], vec![], others)
                .unwrap()
                .into_iter()
                .map(|(name, _)| name)
                .collect()
        };
        assert_eq!(spare(vec![theirs.0.clone()]), ["spare.png"]);
        assert_eq!(spare(vec![]).len(), 4);
    }

    fn spare_assets(lib: &Lib, live: Vec<String>) -> Vec<String> {
        Store::unused_assets_at(lib.0.clone(), live, vec![], vec![])
            .unwrap()
            .into_iter()
            .map(|(name, _)| name)
            .collect()
    }

    #[test]
    fn unused_assets_match_names_the_way_they_are_written() {
        let lib = Lib::new("sweep-names");
        asset(&lib, "1a2b-Screen Shot 2026-11-17 at 10.00.png");
        asset(&lib, "a&b.png");
        asset(&lib, "spare.png");
        // Markdown percent-encodes a space, DocxXML escapes `&`, and a page in
        // a subfolder writes its source relative to itself.
        page_at(
            &lib,
            "note.md",
            "![](/Users/x/Delupad/.assets/1a2b-Screen%20Shot%202026-11-17%20at%2010.00.png)",
        );
        page_at(&lib, "sub/deep.md", "![](../.assets/a&amp;b.png)");
        // One link that does not decode to UTF-8 leaves the rest decodable,
        // and Markdown may escape punctuation with a backslash.
        asset(&lib, "c d.png");
        asset(&lib, "e_f.png");
        page_at(
            &lib,
            "gbk.md",
            "[百度](https://www.baidu.com/s?wd=%C4%E3)\n\n![](.assets/c%20d.png) ![](.assets/e\\_f.png)",
        );
        assert_eq!(
            Store::unused_assets_at(lib.0.clone(), vec![], vec![], vec![]).unwrap(),
            vec![("spare.png".to_string(), 3)]
        );
    }

    /// C04-12: a reference in another case or Unicode form (which still finds the file on macOS and
    /// Windows) keeps the picture out of the sweep.
    #[test]
    fn unused_assets_match_names_in_another_case_or_form() {
        let lib = Lib::new("sweep-fold");
        asset(&lib, "photo.png");
        asset(&lib, "caf\u{e9}.png");
        asset(&lib, "spare.png");
        page_at(
            &lib,
            "note.md",
            "![](.assets/Photo.PNG)\n\n![](.assets/cafe\u{301}.png)",
        );
        assert_eq!(spare_assets(&lib, vec![]), ["spare.png"]);
        // An open editor's source in another case, too.
        page_at(&lib, "note.md", "nothing");
        assert_eq!(
            spare_assets(&lib, vec![".assets/PHOTO.png".into()]),
            ["caf\u{e9}.png", "spare.png"]
        );
    }

    #[test]
    fn unused_assets_read_the_trash_the_history_and_the_backups() {
        let lib = Lib::new("sweep-keep");
        for name in ["trashed.png", "old.png", "backup.png"] {
            asset(&lib, name);
        }
        // Restoring a page, or a version of one, must not bring back a missing picture.
        page_at(
            &lib,
            ".delu/library/trash/9f2.xml",
            "<image src=\"/x/.assets/trashed.png\"/>",
        );
        page_at(
            &lib,
            ".delu/library/history/9f2/1.xml",
            "<image src=\"/x/.assets/old.png\"/>",
        );
        // The `.bak` of a page that is still there, with the picture its
        // current text no longer has.
        page_at(&lib, "note.md", "no pictures now");
        page_at(&lib, "note.md.bak", "![](./.assets/backup.png)");
        assert!(spare_assets(&lib, vec![]).is_empty());
    }

    #[test]
    fn unused_assets_keep_what_an_open_editor_holds() {
        let lib = Lib::new("sweep-live");
        asset(&lib, "unsaved.png");
        asset(&lib, "undone.png");
        // Text not saved yet, and a snapshot Undo can still bring back.
        let live = vec![
            ".assets/unsaved.png".to_string(),
            "/Users/x/Delupad/.assets/undone.png".to_string(),
        ];
        assert!(spare_assets(&lib, live).is_empty());
    }

    #[test]
    fn removing_unused_assets_sets_them_aside_in_the_library() {
        let lib = Lib::new("sweep-move");
        asset(&lib, "spare.png");
        // A name that leaves the folder is not followed.
        let names = vec!["../outside.png".to_string(), "spare.png".to_string()];
        assert_eq!(Store::remove_unused_assets(&lib.0, &names), 1);
        let from = Store::assets_in(&lib.0);
        assert!(!from.join("spare.png").fs_is_file());
        let day = removed(&lib.0.join(".delu/library").join("removed-assets"));
        assert!(day.join("spare.png").fs_is_file());
        // A second sweep of the same name adds a number rather than overwriting.
        asset(&lib, "spare.png");
        assert_eq!(
            Store::remove_unused_assets(&lib.0, &["spare.png".to_string()]),
            1
        );
        assert!(day.join("spare 2.png").fs_is_file());
    }

    /// Bytes that are not text (a Finder `.DS_Store` in the 回收站) are no
    /// reason to give up; a page iCloud has not downloaded is.
    #[test]
    fn unused_assets_refuse_what_they_cannot_see() {
        let lib = Lib::new("sweep-blind");
        asset(&lib, "a.png");
        page_at(&lib, "note.md", "nothing");
        crate::vfs::create_dir_all(lib.0.join(".delu/library/trash")).unwrap();
        crate::vfs::write(
            lib.0.join(".delu/library/trash/.DS_Store"),
            [0u8, 159, 146, 150, 0xff],
        )
        .unwrap();
        assert_eq!(spare_assets(&lib, vec![]), ["a.png"]);
        page_at(&lib, "sub/.cloud.md.icloud", "bplist00");
        assert!(Store::unused_assets_at(lib.0.clone(), vec![], vec![], vec![]).is_err());
    }

    /// A picture pasted into a 本机文件 or a note in a 本机文件夹 is copied into
    /// this library too; an outside folder that cannot be reached stops the sweep.
    #[test]
    fn unused_assets_read_the_files_opened_outside() {
        let lib = Lib::new("sweep-outside");
        for name in ["file.png", "folder.png", "spare.png"] {
            asset(&lib, name);
        }
        let out = Lib::new("sweep-outside-files");
        page_at(&out, "single.md", "![](/x/.assets/file.png)");
        page_at(&out, "dir/deep/n.md", "![](/x/.assets/folder.png)");
        let outside = vec![
            out.0.join("single.md"),
            out.0.join("dir"),
            out.0.join("deleted.md"),
        ];
        assert_eq!(
            Store::unused_assets_at(lib.0.clone(), vec![], outside, vec![]).unwrap(),
            vec![("spare.png".to_string(), 3)]
        );
        assert!(
            Store::unused_assets_at(
                lib.0.clone(),
                vec![],
                vec![out.0.join("unplugged/n.md")],
                vec![]
            )
            .is_err()
        );
    }

    /// What a sweep set aside waits in a folder named by its day, cleared by
    /// that name once older than the 回收站's days: a moved file keeps an old
    /// write time, which must not count.
    #[test]
    fn removed_assets_are_cleared_by_the_day_they_were_removed() {
        let lib = Lib::new("sweep-days");
        let gone = lib.0.join(".delu/library/removed-assets");
        page_at(
            &lib,
            ".delu/library/removed-assets/2001-02-03/old.png",
            "png",
        );
        page_at(&lib, ".delu/library/removed-assets/notes.txt", "kept");
        asset(&lib, "spare.png");
        assert_eq!(
            Store::remove_unused_assets(&lib.0, &["spare.png".to_string()]),
            1
        );
        assert!(!gone.join("2001-02-03").fs_exists() && gone.join("notes.txt").fs_is_file());
        assert!(removed(&gone).join("spare.png").fs_is_file());
    }

    #[test]
    fn a_library_without_an_asset_folder_has_nothing_to_sweep() {
        let lib = Lib::new("sweep-none");
        page_at(&lib, "note.md", "no pictures here");
        assert!(spare_assets(&lib, vec![]).is_empty());
    }

    /// 正文字号 goes with the top-level folder like its theme and font; a look saved
    /// before it existed reads as the theme's size.
    #[test]
    fn look_keeps_doc_size() {
        let lib = Lib::new("look");
        lib.migrated();
        let old = FolderLook {
            theme: Some("craft".into()),
            feishu: Some(true),
            doc_family: Some("Songti SC".into()),
            doc_size: None,
        };
        Store::save_look_at(&lib.0, &old).unwrap();
        assert_eq!(Store::look_at(&lib.0).doc_size, None);
        let look = FolderLook {
            doc_size: Some("large".into()),
            ..old
        };
        Store::save_look_at(&lib.0, &look).unwrap();
        assert_eq!(Store::look_at(&lib.0), look);
    }

    /// #406: a document still only in iCloud is listed by its file name and
    /// not read (reading downloads it), and loading it fails at once; once
    /// it is here it is read as usual.
    #[test]
    fn cloud_only_documents_are_listed_unread() {
        let lib = Lib::new("dataless");
        let mut s = lib.open();
        s.create_from(&doc("本地")).unwrap();
        let _ = s.list();
        let file = lib.0.join("云端笔记.xml");
        crate::vfs::write(&file, docxml::serialize(&doc("标题在文件里"))).unwrap();
        crate::vfs::set_dataless(&file, true);
        let mut s = lib.open();
        // The first list finds the new file, which re-reads 本地 (paths changed).
        let _ = s.list();
        DOC_READS.with(|n| n.set(0));
        let list = s.list();
        assert_eq!(DOC_READS.with(|n| n.get()), 0, "云端笔记 must not be read");
        let cloud = list
            .iter()
            .find(|e| e.title == "云端笔记")
            .expect("listed by its file name");
        assert!(cloud.body.is_empty());
        assert_eq!(s.cloud_only(&cloud.id), Some(file.clone()));
        assert_eq!(s.load(&cloud.id).unwrap_err().to_string(), NOT_DOWNLOADED);
        // Not cached as read: once downloaded, the next list reads it.
        crate::vfs::set_dataless(&file, false);
        assert_eq!(s.cloud_only(&cloud.id), None);
        let list = s.list();
        assert!(list.iter().any(|e| e.title == "标题在文件里"));
        assert_eq!(s.load(&cloud.id).unwrap().title.text, "标题在文件里");
    }

    /// #406: the library's own files still only in iCloud are passed over
    /// with a warning: not restored from `.bak`, not set aside as
    /// `.corrupt-`, and never written over (another device's data).
    #[test]
    fn cloud_only_library_files_are_held_not_replaced() {
        let lib = Lib::new("dataless-meta");
        let mut s = lib.open();
        let id = s.create_from(&doc("一")).unwrap();
        s.set_pinned(&id, true).unwrap();
        let other = meta::dir(&lib.0).join("other-device.json");
        crate::vfs::write(&other, b"{}").unwrap();
        let trash = lib.0.join(INTERNAL).join("trash").join("index.json");
        crate::vfs::create_dir_all(trash.parent().unwrap()).unwrap();
        crate::vfs::write(&trash, b"{}").unwrap();
        // Every one of this device's files.
        let own = meta::dir(&lib.0).join(device().id);
        let mine: Vec<PathBuf> = crate::vfs::read_dir(&own)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .collect();
        let (before, marker) = (
            mine.iter()
                .map(|p| crate::vfs::read(p).unwrap())
                .collect::<Vec<_>>(),
            lib.0.join(INTERNAL).join("format.json"),
        );
        let format = crate::vfs::read(&marker).unwrap();
        for f in mine.iter().chain([&other, &trash, &marker]) {
            crate::vfs::set_dataless(f, true);
        }
        let mut s = lib.open();
        for what in [
            "Note index",
            "other-device.json",
            "Trash index",
            "format.json",
        ] {
            assert!(
                s.warnings.iter().any(|w| w == &not_downloaded(what)),
                "{what}: {:?}",
                s.warnings
            );
        }
        assert!(
            s.warnings
                .iter()
                .all(|w| !w.contains("backup") && !w.contains("damaged")),
            "{:?}",
            s.warnings
        );
        // The marker cannot be read: 5, the oldest with device files, until a write reads it.
        assert_eq!(Store::format_at(&lib.0), 5);
        // This device's changes can't go to its file now: refused, not written over.
        let _ = s.list();
        assert!(s.create_from(&doc("二")).is_err());
        assert_eq!(
            mine.iter()
                .map(|p| crate::vfs::read(p).unwrap())
                .collect::<Vec<_>>(),
            before
        );
        assert_eq!(crate::vfs::read(&marker).unwrap(), format);
        let names: Vec<String> = crate::vfs::read_dir(meta::dir(&lib.0))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(names.iter().all(|n| !n.contains(".corrupt-")), "{names:?}");
    }

    /// #406: 回收站 lists a page still only in iCloud without reading it.
    #[test]
    fn cloud_only_trash_is_listed_unread() {
        let lib = Lib::new("dataless-trash");
        let mut s = lib.open();
        let id = s.create_from(&doc("要删")).unwrap();
        s.delete(&id, None).unwrap();
        crate::vfs::set_dataless(&s.trash_path(&id), true);
        let t = s.list_trash();
        assert_eq!(t.len(), 1);
        crate::vfs::write(s.trash_path(&id), b"not even xml").unwrap();
        // Read, it would not parse either: what shows comes from the index.
        assert_eq!(s.list_trash()[0].id, id);
    }

    /// v0.1.14's `image_path_in` (before docs/architecture/FORMAT.md's rule, without its
    /// moved-library fallback): what an older build makes of a source.
    fn image_path_v0_1_14(root: &Path, src: &str) -> Option<PathBuf> {
        let p = PathBuf::from(src.strip_prefix("file://").unwrap_or(src));
        if p.fs_is_absolute() {
            return Some(p);
        }
        (!src.is_empty() && !src.contains(':') && src.contains('/')).then(|| root.join(p))
    }

    /// The library's own files are written relative to it with `/`, whatever
    /// the system, and read back as paths here (docs/architecture/FORMAT.md); an older build
    /// finds them too, so FORMAT stays. Files outside the library and links stay
    /// as written.
    #[test]
    fn sources_are_written_relative_to_the_library() {
        let lib = Lib::new("portable");
        let mut s = lib.open();
        let assets = Store::assets_in(&lib.0);
        crate::vfs::create_dir_all(crate::paths::resolve("files/u", &assets)).unwrap();
        for f in ["p.png", "c.png", "files/u/说明.pdf"] {
            crate::vfs::write(crate::paths::resolve(f, &assets), b"x").unwrap();
        }
        let outside = crate::test_dir::test_dir("qmd-outside").join("outside.png");
        crate::vfs::write(&outside, b"x").unwrap();
        let abs = |p: &Path| crate::docxml::esc_attr(&p.to_string_lossy());
        let page = |c: &str, p: &str, o: &str, f: &str| {
            format!(
                "<title cover=\"{c}\">页</title>\n<img src=\"{p}\"/>\n<img src=\"{o}\"/>\n<img src=\"https://example.com/b.png\"/>\n<p>附件：<source path=\"{f}\" name=\"说明.pdf\"/></p>\n<figure view-type=\"Preview\"><source path=\"{f}\" name=\"说明.pdf\"/></figure>\n"
            )
        };
        let doc = docxml::parse(&page(
            &abs(&assets.join("c.png")),
            &abs(&assets.join("p.png")),
            &abs(&outside),
            &abs(&crate::paths::resolve("files/u/说明.pdf", &assets)),
        ))
        .unwrap();
        let id = s.create_from(&doc).unwrap();
        let written = crate::vfs::read_to_string(s.path(&id)).unwrap();
        let canonical = |x: String| docxml::serialize(&docxml::parse(&x).unwrap());
        let want = canonical(page(
            ".assets/c.png",
            ".assets/p.png",
            &abs(&outside),
            ".assets/files/u/说明.pdf",
        ));
        assert_eq!(written, want);
        // Read back: the same paths as before it was written.
        let back = s.load_for_edit(&id, false).unwrap();
        assert_eq!(docxml::serialize(&back), docxml::serialize(&doc));
        // Saved unchanged, the same bytes.
        s.save(&id, &back).unwrap();
        assert_eq!(crate::vfs::read_to_string(s.path(&id)).unwrap(), want);
        // An older build reads each of the library's files where it is.
        for src in [".assets/c.png", ".assets/p.png", ".assets/files/u/说明.pdf"] {
            assert!(
                image_path_v0_1_14(&lib.0, src).is_some_and(|p| p.fs_is_file()),
                "{src}"
            );
        }
        let _ = crate::vfs::remove_file(&outside);
    }

    /// A page from before the rule keeps absolute paths: this computer's from
    /// where the library was, another system's (`C:\…` on a Mac, `/Users/…` on
    /// Windows). Each finds the file in this library's images folder and is
    /// written relative at the next save; one found nowhere stays as written.
    #[test]
    fn absolute_sources_from_elsewhere_become_relative() {
        let lib = Lib::new("portable-old");
        let mut s = lib.open();
        let assets = Store::assets_in(&lib.0);
        crate::vfs::create_dir_all(crate::paths::resolve("files/u", &assets)).unwrap();
        for f in ["p.png", "c.png", "files/u/说明.pdf"] {
            crate::vfs::write(crate::paths::resolve(f, &assets), b"x").unwrap();
        }
        let id = s.create_from(&doc("页")).unwrap();
        let moved = crate::test_dir::test_dir("delu-elsewhere")
            .join("qmd-library-was-here")
            .join(".assets")
            .join("files")
            .join("u")
            .join("说明.pdf");
        let page = |c: &str, p: &str, f: &str, gone: &str| {
            format!(
                "<title cover=\"{c}\">页</title>\n<img src=\"{p}\"/>\n<img src=\"{gone}\"/>\n<p>附件：<source path=\"{f}\" name=\"说明.pdf\"/></p>\n"
            )
        };
        let gone = "C:\\Users\\me\\Pictures\\别处.png";
        let old = page(
            "C:\\Users\\me\\Documents\\Delupad\\.assets\\c.png",
            "/Users/me/Documents/Delupad/.assets/p.png",
            &crate::docxml::esc_attr(&moved.to_string_lossy()),
            gone,
        );
        crate::vfs::write(s.path(&id), &old).unwrap();
        let here = s.load_for_edit(&id, false).unwrap();
        let shown: Vec<String> = here
            .cover
            .iter()
            .map(|c| c.src.clone())
            .chain(here.asset_sources())
            .collect();
        let found = |f: &str| {
            crate::paths::resolve(f, &assets)
                .to_string_lossy()
                .into_owned()
        };
        assert_eq!(
            shown,
            [
                found("c.png"),
                found("p.png"),
                gone.to_string(),
                found("files/u/说明.pdf")
            ]
        );
        // A page keeps its images' paths as written and reads them here too.
        for w in [
            "C:\\Users\\me\\Documents\\Delupad\\.assets\\p.png",
            "/Users/me/Documents/Delupad/.assets/p.png",
            ".assets\\p.png",
            ".assets/p.png",
        ] {
            assert_eq!(image_path_in(&lib.0, w), Some(assets.join("p.png")), "{w}");
        }
        // Found nowhere: on Windows it is this system's path, kept for the caller to find missing.
        assert!(image_path_in(&lib.0, gone).is_none_or(|p| !p.fs_is_file()));
        s.save(&id, &here).unwrap();
        let want = docxml::serialize(
            &docxml::parse(&page(
                ".assets/c.png",
                ".assets/p.png",
                ".assets/files/u/说明.pdf",
                &crate::docxml::esc_attr(gone),
            ))
            .unwrap(),
        );
        assert_eq!(crate::vfs::read_to_string(s.path(&id)).unwrap(), want);
    }

    /// #464: a Markdown note an older build wrote with absolute paths to the library's pictures
    /// (Windows' `D:\\App%20File\\mynote\\.assets\\x.png`, this Mac's, mixed separators) shows
    /// them, and the next save of an edit writes them relative to the note with `/`, as Obsidian on a phone reads them.
    #[test]
    fn a_markdown_notes_old_absolute_pictures_become_relative() {
        let lib = Lib::new("md-absolute");
        let mut s = lib.open();
        let assets = Store::assets_in(&lib.0);
        crate::vfs::create_dir_all(&assets).unwrap();
        for f in ["a.png", "b.png", "c.png"] {
            crate::vfs::write(assets.join(f), b"x").unwrap();
        }
        crate::vfs::create_dir_all(lib.0.join("工作")).unwrap();
        let here = assets.join("c.png").to_string_lossy().replace(' ', "%20");
        crate::vfs::write(lib.0.join("工作/旧.md"), format!("![](D:\\App%20File\\mynote\\.assets\\a.png)\n\n![](D:\\AppData\\mynote\\.assets/b.png)\n\n![]({here})\n")).unwrap();
        let id = s
            .list()
            .into_iter()
            .find(|e| e.meta.rel == "工作/旧.md")
            .unwrap()
            .id;
        let doc = s.load_for_edit(&id, false).unwrap();
        let shown: Vec<PathBuf> = doc.asset_sources().into_iter().map(PathBuf::from).collect();
        assert_eq!(
            shown,
            [
                assets.join("a.png"),
                assets.join("b.png"),
                assets.join("c.png")
            ]
        );
        let mut doc = doc;
        doc.blocks.push(crate::model::Block::text("新"));
        s.save(&id, &doc).unwrap();
        assert_eq!(
            crate::vfs::read_to_string(s.path(&id)).unwrap(),
            "![](../.assets/a.png)\n\n![](../.assets/b.png)\n\n![](../.assets/c.png)\n\n新\n"
        );
    }

    /// docs/architecture/FORMAT.md's rule, for every writer: what a library holds names its
    /// own files relative, with `/`. Every file each one writes (a page, a
    /// Markdown page in a folder, one outside the library with its copies,
    /// 思源导入, the library's own records) is scanned for a `\`, a
    /// drive letter or the library's absolute path. (A file outside the
    /// library keeps its absolute path: the test uses none.)
    #[test]
    fn no_writer_keeps_a_platform_path() {
        let lib = Lib::new("portable-guard");
        let mut s = lib.open();
        let assets = Store::assets_in(&lib.0);
        crate::vfs::create_dir_all(crate::paths::resolve("files/u", &assets)).unwrap();
        for f in ["p.png", "c.png", "files/u/说明.pdf"] {
            crate::vfs::write(crate::paths::resolve(f, &assets), b"x").unwrap();
        }
        let abs =
            |f: &str| crate::docxml::esc_attr(&crate::paths::resolve(f, &assets).to_string_lossy());
        // As pasting, inserting and importing leave them in memory: absolute.
        let page = docxml::parse(&format!("<title cover=\"{}\">页</title>\n<img src=\"{}\"/>\n<p>附件：<source path=\"{f}\" name=\"说明.pdf\"/></p>\n<figure view-type=\"Preview\"><source path=\"{f}\" name=\"说明.pdf\"/></figure>\n", abs("c.png"), abs("p.png"), f = abs("files/u/说明.pdf"))).unwrap();
        let folder = s.create_folder("工作", None).unwrap();
        s.create_from(&page).unwrap();
        s.create_from_in(&page, Some(&folder)).unwrap();
        // Markdown in the library: 导入 Markdown (its pictures copied into the library first), at
        // the top and in a folder, and one moved into a folder afterwards (the move rewrites it).
        s.create_markdown(&page, "").unwrap();
        s.create_markdown_in(&page, "", Some(&folder)).unwrap();
        let md = s.create_markdown(&page, "").unwrap();
        s.set_parent(&md, Some(&folder)).unwrap();
        // A Markdown file outside the library: the library's files copied beside it.
        let outside = crate::test_dir::test_dir("qmd-outside");
        let out = crate::markdown::write_file_with(
            &page,
            "",
            &crate::markdown::Options {
                library_dir: Some(&lib.0),
                base: Some(&outside),
                name: Some("外面"),
                ..Default::default()
            },
        );
        crate::vfs::write(outside.join("外面.md"), &out.text).unwrap();
        assert!(!out.files.is_empty());
        for (from, rel) in &out.files {
            let to = crate::paths::resolve(rel, &outside);
            crate::vfs::create_dir_all(to.parent().unwrap()).unwrap();
            crate::vfs::copy(from, to).unwrap();
        }
        fn files(dir: &Path, out: &mut Vec<PathBuf>) {
            for e in crate::vfs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.fs_is_dir() {
                    files(&p, out)
                } else {
                    out.push(p)
                }
            }
        }
        let mut written = vec![];
        files(&lib.0, &mut written);
        files(&outside, &mut written);
        let drive = regex::Regex::new(r#"(^|[^A-Za-z0-9])[A-Za-z]:[\\/]"#).unwrap();
        let texts = ["xml", "md", "excalidraw", "json"];
        let source = regex::Regex::new(r#"\]\(([^)\s]+)\)|src="([^"]+)""#).unwrap();
        let (mut scanned, mut mds) = (0, 0);
        for p in written.iter().filter(|p| {
            p.extension()
                .is_some_and(|e| texts.contains(&&*e.to_string_lossy()))
        }) {
            let text = crate::vfs::read_to_string(p).unwrap();
            // JSON escapes its own (`\"`, `\n`, `\u…`); a path's `\` is `\\` there.
            let slash = if p.extension().is_some_and(|e| e != "md" && e != "xml") {
                text.contains("\\\\")
            } else {
                text.contains('\\')
            };
            assert!(
                !slash && !drive.is_match(&text) && !text.contains(&*lib.0.to_string_lossy()),
                "{}:\n{text}",
                p.display()
            );
            // A Markdown file's pictures and files are relative to it, as other editors read them;
            // a version is the text as it was where the page then was.
            if p.extension().is_some_and(|e| e == "md")
                && !p.starts_with(lib.0.join(".delu/library").join("history"))
            {
                for src in source
                    .captures_iter(&text)
                    .map(|c| c.get(1).or(c.get(2)).unwrap().as_str())
                    .filter(|s| !s.contains("://"))
                {
                    assert!(
                        crate::paths::resolve(
                            &crate::markdown::percent_decode(src),
                            p.parent().unwrap()
                        )
                        .fs_is_file(),
                        "{src} in {}:\n{text}",
                        p.display()
                    );
                    mds += 1;
                }
            }
            scanned += 1;
        }
        assert!(scanned >= 10 && mds >= 12, "{scanned} {mds}");
    }

    /// 创建副本 of a folder (批量管理): the folder with everything in it, each
    /// page as its kind, links out of it still pointing where they did; one undo takes
    /// the whole copy away and leaves the original as it was.
    #[test]
    fn duplicating_a_folder_copies_everything_in_it() {
        let lib = Lib::new("dup-folder");
        let mut s = lib.open();
        let other = s.create_from(&doc("其他")).unwrap();
        let f = s.create_folder("资料", None).unwrap();
        let a = s
            .create_from_in(&linking("甲", &[(&other, "其他")]), Some(&f))
            .unwrap();
        s.set_width(&a, PageWidth::Wide).unwrap();
        s.create_markdown_in(&doc("笔记"), "---\ntags: [x]\n---\n", Some(&f))
            .unwrap();
        let sub = s.create_folder("子夹", Some(&f)).unwrap();
        s.create_from_in(&doc("乙"), Some(&sub)).unwrap();
        let journal = s.track_file_changes();
        let copy = s.duplicate(&f, "资料 副本").unwrap();
        let changes = journal.take();
        for rel in [
            "资料 副本/甲.xml",
            "资料 副本/笔记.md",
            "资料 副本/子夹/乙.xml",
        ] {
            assert!(s.abs(rel).fs_is_file(), "{rel}");
        }
        assert!(
            crate::vfs::read_to_string(s.abs("资料 副本/甲.xml"))
                .unwrap()
                .contains("href=\"../其他.xml\"")
        );
        assert!(
            crate::vfs::read_to_string(s.abs("资料 副本/笔记.md"))
                .unwrap()
                .starts_with("---\ntags: [x]")
        );
        let list = s.list();
        let inside = |p: &str| {
            list.iter()
                .filter(|e| e.meta.parent.as_deref() == Some(p))
                .count()
        };
        assert_eq!((inside(&copy), inside(&f)), (3, 3));
        assert!(list.iter().any(|e| e.meta.parent.as_deref() == Some(&copy)
            && e.title == "甲"
            && e.meta.width == PageWidth::Wide));
        assert_eq!(s.index[&copy].parent, None, "beside the original");
        // 撤销: one step, the copy goes; the original stays.
        s.apply_file_history(&changes, false).unwrap();
        assert!(!s.abs("资料 副本").fs_exists() && !s.index.contains_key(&copy));
        assert!(s.abs("资料/子夹/乙.xml").fs_is_file());
        s.apply_file_history(&changes, true).unwrap();
        assert!(s.abs("资料 副本/子夹/乙.xml").fs_is_file());
    }

    /// A folder's copy links within itself (BATCH_FOLDERS.md「后续」): a mention, a plain link to
    /// a file that point at a page copied with it point at the copy, in
    /// a folder inside it too; what points outside the folder points where it did. One undo.
    #[test]
    fn a_folders_copy_links_to_its_own_pages() {
        let lib = Lib::new("dup-links");
        let mut s = lib.open();
        let other = s.create_from(&doc("其他")).unwrap();
        let f = s.create_folder("资料", None).unwrap();
        let b = s.create_from_in(&doc("乙"), Some(&f)).unwrap();
        let sub = s.create_folder("子夹", Some(&f)).unwrap();
        let c = s
            .create_from_in(&linking("丙", &[(&b, "乙")]), Some(&sub))
            .unwrap();
        s.create_from_in(
            &linking("甲", &[(&b, "乙"), (&c, "丙"), (&other, "其他")]),
            Some(&f),
        )
        .unwrap();
        let linked = |title: &str, hrefs: &[&str]| {
            let mut d = doc(title);
            for h in hrefs {
                let mut b = crate::model::Block::text("");
                b.text.push(
                    h,
                    crate::model::Marks {
                        link: Some(h.to_string()),
                        ..Default::default()
                    },
                );
                d.blocks.push(b);
            }
            d
        };
        // Markdown and DocxXML pages link to files by path, `../资料/…` the long way round too.
        s.create_markdown_in(
            &linked("笔记", &["乙.xml", "子夹/丙.xml", "../其他.xml"]),
            "",
            Some(&f),
        )
        .unwrap();
        s.create_from_in(
            &linked("文件", &["../资料/子夹/丙.xml", "../其他.xml"]),
            Some(&f),
        )
        .unwrap();
        let journal = s.track_file_changes();
        let copy = s.duplicate(&f, "资料 副本").unwrap();
        let changes = journal.take();
        let read = |s: &Store, rel: &str| crate::vfs::read_to_string(s.abs(rel)).unwrap();
        let id_of = |s: &Store, rel: &str| {
            s.index
                .iter()
                .find(|(_, m)| m.rel == rel)
                .unwrap()
                .0
                .clone()
        };
        let targets = |s: &Store, rel: &str| {
            s.load(&id_of(s, rel))
                .unwrap()
                .doc_links()
                .into_iter()
                .map(|l| l.target)
                .collect::<Vec<_>>()
        };
        let (b2, c2) = (
            id_of(&s, "资料 副本/乙.xml"),
            id_of(&s, "资料 副本/子夹/丙.xml"),
        );
        // Mentions: as paths on disk, and as the copies' ids once read.
        let a2 = read(&s, "资料 副本/甲.xml");
        assert!(
            a2.contains("href=\"乙.xml\"")
                && a2.contains("href=\"子夹/丙.xml\"")
                && a2.contains("href=\"../其他.xml\""),
            "{a2}"
        );
        assert_eq!(
            targets(&s, "资料 副本/甲.xml"),
            [b2.clone(), c2, other.clone()]
        );
        assert_eq!(
            targets(&s, "资料 副本/子夹/丙.xml"),
            [b2],
            "out of a folder inside, to the copy"
        );
        let md = read(&s, "资料 副本/笔记.md");
        assert!(
            md.contains("(乙.xml)") && md.contains("(子夹/丙.xml)") && md.contains("(../其他.xml)"),
            "{md}"
        );
        let file = read(&s, "资料 副本/文件.xml");
        assert!(
            file.contains("href=\"子夹/丙.xml\"") && file.contains("href=\"../其他.xml\""),
            "{file}"
        );
        // The original as it was.
        assert!(
            !read(&s, "资料/文件.xml").contains("副本")
                && !read(&s, "资料/笔记.md").contains("副本")
        );
        assert_eq!(targets(&s, "资料/甲.xml"), [b, c, other]);
        // 撤销 takes the copy away in one step; 重做 brings it back linked to itself.
        s.apply_file_history(&changes, false).unwrap();
        assert!(!s.abs("资料 副本").fs_exists() && s.abs("资料/子夹/丙.xml").fs_is_file());
        s.apply_file_history(&changes, true).unwrap();
        assert!(read(&s, "资料 副本/文件.xml").contains("href=\"子夹/丙.xml\""));
        assert_eq!(
            targets(&s, "资料 副本/子夹/丙.xml"),
            [id_of(&s, "资料 副本/乙.xml")]
        );
        assert_eq!(s.index[&copy].parent, None);
    }

    /// A folder's 正文 follows the copy's name, so the copy is a document with
    /// child pages too; the 正文 copied alone goes beside its folder.
    #[test]
    fn duplicating_a_page_with_children_keeps_its_shape() {
        let lib = Lib::new("dup-note");
        let mut s = lib.open();
        let outer = s.create_folder("外", None).unwrap();
        let plan = s.create_from_in(&doc("方案"), Some(&outer)).unwrap();
        s.create_child(&plan, &linking("子页", &[(&plan, "方案")]), false)
            .unwrap();
        let folder = s.folder_of_note(&plan).unwrap();
        let copy = s.duplicate(&folder, "方案 副本").unwrap();
        assert!(
            s.abs("外/方案 副本/方案 副本.xml").fs_is_file()
                && s.abs("外/方案 副本/子页.xml").fs_is_file()
        );
        let note = s.note_of(&copy).unwrap();
        // The child page mentions its 正文: the copy's, under its new name.
        assert!(
            crate::vfs::read_to_string(s.abs("外/方案 副本/子页.xml"))
                .unwrap()
                .contains("href=\"方案 副本.xml\"")
        );
        let child = s
            .index
            .iter()
            .find(|(_, m)| m.rel == "外/方案 副本/子页.xml")
            .unwrap()
            .0
            .clone();
        assert_eq!(s.load(&child).unwrap().doc_links()[0].target, note);
        let alone = s.duplicate(&plan, "方案 副本 2").unwrap();
        assert_eq!(
            s.index[&alone].parent.as_deref(),
            Some(outer.as_str()),
            "beside its folder, not a child page of it"
        );
        assert!(s.abs("外/方案 副本 2.md").fs_is_file());
    }

    /// 创建副本 runs on a background writer (`tree_writer`), as 删除 does: the
    /// window's library reads the copies back, and its 撤销 takes them away.
    #[test]
    fn duplicating_runs_on_a_background_writer() {
        let lib = Lib::new("dup-background");
        let mut s = lib.open();
        let f = s.create_folder("夹", None).unwrap();
        for t in ["一", "二", "三"] {
            s.create_from_in(&doc(t), Some(&f)).unwrap();
        }
        let lone = s.create_from(&doc("单篇")).unwrap();
        let mut writer = s.tree_writer();
        let (made, changes) = std::thread::spawn(move || {
            let journal = writer.track_file_changes();
            let made: Vec<String> = [(&f, "夹 副本"), (&lone, "单篇 副本")]
                .iter()
                .map(|(id, t)| writer.duplicate(id, t).unwrap())
                .collect();
            (made, journal.take())
        })
        .join()
        .unwrap();
        let list = s.list();
        assert!(made.iter().all(|id| list.iter().any(|e| &e.id == id)));
        assert_eq!(
            list.iter()
                .filter(|e| e.meta.parent.as_deref() == Some(made[0].as_str()))
                .count(),
            3
        );
        assert_eq!(
            changes.len(),
            5,
            "the folder, its three pages and the document"
        );
        s.apply_file_history(&changes, false).unwrap();
        assert!(
            !s.abs("夹 副本").fs_exists()
                && !s.abs("单篇 副本.xml").fs_exists()
                && s.abs("夹/三.xml").fs_is_file()
        );
    }

    /// 批量管理's 移动到 with folders: a folder never goes into itself or below
    /// it; one moved carries its pages and their links along, and 撤销 puts it
    /// all back.
    #[test]
    fn moving_folders_together_and_back() {
        let lib = Lib::new("move-folders");
        let mut s = lib.open();
        let other = s.create_from(&doc("其他")).unwrap();
        let (a, b) = (
            s.create_folder("甲", None).unwrap(),
            s.create_folder("乙", None).unwrap(),
        );
        let inner = s.create_folder("内", Some(&a)).unwrap();
        s.create_from_in(&linking("页", &[(&other, "其他")]), Some(&inner))
            .unwrap();
        assert!(
            s.move_in_tree(&a, Some(&inner), None).is_err()
                && s.move_in_tree(&a, Some(&a), None).is_err()
        );
        let journal = s.track_file_changes();
        s.move_in_tree(&a, Some(&b), None).unwrap();
        let changes = journal.take();
        assert!(
            crate::vfs::read_to_string(s.abs("乙/甲/内/页.xml"))
                .unwrap()
                .contains("href=\"../../../其他.xml\"")
        );
        s.apply_file_history(&changes, false).unwrap();
        assert!(
            crate::vfs::read_to_string(s.abs("甲/内/页.xml"))
                .unwrap()
                .contains("href=\"../../其他.xml\"")
        );
        assert!(!s.abs("乙/甲").fs_exists());
    }
}

/// The saved copy of a library keeps its folder name in every path ("Field Notes/a.md"). When the folder's name
/// has changed since (an app update renamed the library), the one saved top-level folder is the library: its name is
/// the old one and `root_name` the new. `None` when the names already agree, or the saved copy is not a single
/// library folder.
pub fn renamed_top<'a>(tops: impl IntoIterator<Item = &'a str>, root_name: &str) -> Option<String> {
    let mut found: Vec<&str> = Vec::new();
    for t in tops {
        if t == root_name {
            return None;
        }
        if !t.starts_with('.') && !found.contains(&t) {
            found.push(t);
        }
    }
    match found.as_slice() {
        [one] => Some((*one).to_owned()),
        _ => None,
    }
}

/// The path with its first folder renamed from `old` to `new`.
pub fn rename_top(path: &str, old: &str, new: &str) -> String {
    match path.split_once('/') {
        Some((first, rest)) if first == old => format!("{new}/{rest}"),
        None if path == old => new.to_owned(),
        _ => path.to_owned(),
    }
}

#[cfg(test)]
mod web_rename_tests {
    use super::{rename_top, renamed_top};

    #[test]
    fn a_library_saved_under_its_old_folder_name_still_opens() {
        // saved as "Field Notes", the library is now called "Umbrella Notes": the one folder is the library
        let tops = ["Field Notes", "Field Notes", ".delu"];
        assert_eq!(
            renamed_top(tops, "Umbrella Notes").as_deref(),
            Some("Field Notes")
        );
        // names agree: nothing to do
        assert_eq!(
            renamed_top(["Umbrella Notes", ".delu"], "Umbrella Notes"),
            None
        );
        // two folders and neither is the library: no guess
        assert_eq!(renamed_top(["A", "B"], "Umbrella Notes"), None);
        assert_eq!(renamed_top([], "Umbrella Notes"), None);
    }

    #[test]
    fn the_first_folder_is_renamed_and_only_it() {
        assert_eq!(rename_top("Old/a/b.md", "Old", "New"), "New/a/b.md");
        assert_eq!(rename_top("Old", "Old", "New"), "New");
        assert_eq!(rename_top("Oldish/x", "Old", "New"), "Oldish/x");
    }
}

/// How many times each id went to another file by what the files read (`paired.json`).
fn load_paired(path: &Path) -> BTreeMap<String, u32> {
    crate::vfs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// What `note_ids` promises Delu Sync (sync-protocol section 4), each time on a library opened
/// afresh, as a round does.
#[cfg(test)]
mod note_ids_tests {
    use super::*;

    fn opened(root: &Path) -> Store {
        Store::open_library(root.to_path_buf()).expect("opens")
    }

    fn ids(root: &Path) -> BTreeMap<String, String> {
        opened(root).note_ids().expect("a library")
    }

    fn lib(files: &[&str]) -> PathBuf {
        let root = crate::test_dir::test_dir("delu-note-ids");
        for path in files {
            std::fs::write(root.join(path), format!("the note {path}\n")).expect("written");
        }
        opened(&root).list();
        root
    }

    fn rename(root: &Path, from: &str, to: &str) {
        std::fs::rename(root.join(from), root.join(to)).expect("renamed");
    }

    fn write(root: &Path, path: &str, text: &str) {
        std::fs::write(root.join(path), text).expect("written");
    }

    fn relocate(root: &Path, id: &str, to: &str) {
        let mut store = opened(root);
        store.list();
        store
            .relocate(&[(id.to_owned(), to.to_owned())])
            .expect("moved");
    }

    #[test]
    fn a_note_keeps_its_id_when_renamed_here_or_by_another_app() {
        let root = lib(&["a.md", "b.md"]);
        let was = ids(&root);
        relocate(&root, &was["a.md"], "in the app.md");
        rename(&root, "b.md", "outside.md");
        let is = ids(&root);
        assert_eq!(is["in the app.md"], was["a.md"]);
        assert_eq!(is["outside.md"], was["b.md"]);
    }

    #[test]
    fn a_file_moved_aside_unseen_leaves_the_id_at_its_path() {
        let root = lib(&["a.md"]);
        let was = ids(&root);
        rename(&root, "a.md", "aside.md");
        write(&root, "a.md", "new\n");
        let is = ids(&root);
        assert_eq!(is["a.md"], was["a.md"]);
        assert_ne!(is["aside.md"], was["a.md"]);
    }

    #[test]
    fn a_move_the_store_saw_keeps_the_id_with_the_note() {
        let root = lib(&["a.md"]);
        let was = ids(&root);
        rename(&root, "a.md", "aside.md");
        ids(&root);
        write(&root, "a.md", "new\n");
        let is = ids(&root);
        assert_eq!(is["aside.md"], was["a.md"]);
        assert_ne!(is["a.md"], was["a.md"]);
    }

    #[test]
    fn a_file_found_again_at_its_path_has_its_old_id_and_a_copy_a_new_one() {
        let root = lib(&["a.md"]);
        let was = ids(&root);
        std::fs::remove_file(root.join("a.md")).expect("deleted");
        ids(&root);
        write(&root, "a.md", "back\n");
        std::fs::copy(root.join("a.md"), root.join("copy.md")).expect("copied");
        let is = ids(&root);
        assert_eq!(is["a.md"], was["a.md"]);
        assert_ne!(is["copy.md"], was["a.md"]);
    }

    #[test]
    fn a_deleted_notes_id_on_another_file_is_marked() {
        let root = lib(&["t.md"]);
        let id = ids(&root)["t.md"].clone();
        relocate(&root, &id, "tt.md");
        let mut store = opened(&root);
        store.list();
        store.trash_one(&id, None).expect("trashed");
        write(&root, "t.md", "another\n");
        assert_eq!(ids(&root)["t.md"], format!("{id}'"));
    }

    #[test]
    fn the_older_record_of_a_path_brings_its_id() {
        let ours = crate::test_dir::test_dir("delu-note-ids-ours");
        let theirs = crate::test_dir::test_dir("delu-note-ids-theirs");
        let made = |root: &Path, device: &str| {
            let me = Device {
                id: device.to_owned(),
                name: device.to_owned(),
                ..super::device()
            };
            let mut store =
                Store::open_as(root.to_path_buf(), &library_key(root), me).expect("opens");
            let (id, _) = store.create().expect("made");
            let path = store.note_ids().expect("a library");
            (
                id.clone(),
                path.into_iter()
                    .find(|(_, at)| *at == id)
                    .expect("listed")
                    .0,
            )
        };
        let (older, path) = made(&theirs, "bbbb");
        std::thread::sleep(std::time::Duration::from_millis(5));
        let (newer, same) = made(&ours, "aaaa");
        assert_eq!(path, same);
        let record = |root: &Path| meta::dir(root).join("bbbb");
        crate::vfs::create_dir_all(record(&ours)).expect("made");
        for entry in std::fs::read_dir(record(&theirs)).expect("its records") {
            let from = entry.expect("an entry").path();
            let to = record(&ours).join(from.file_name().expect("a name"));
            std::fs::copy(&from, to).expect("arrived");
        }
        let is = ids(&ours)[&path].clone();
        assert_eq!(is, older);
        assert_ne!(is, newer);
    }
}
