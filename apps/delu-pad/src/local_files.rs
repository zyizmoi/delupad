//! A Markdown file opened on its own (打开文件…, the Finder's Open With, the Dock):
//! edited where it is in a window of its own, never listed in the sidebar, which
//! holds top-level folders only (folders opened the same way are `local_folders.rs`).
//! The library keeps an id for it, for 最近浏览 and so it opens as the same page.

use crate::app::Workspace;
use crate::settings::tr;
use crate::store::{Entry, EntryKey};
use crate::ui::ToastKind;
use delu_doc::vfs::PathExt as _;
use futures::StreamExt as _;
use gpui::*;
use std::path::PathBuf;

/// What 打开文件… offers: Markdown, edited in place.
pub const MARKDOWN_EXTS: [&str; 3] = ["md", "markdown", "mdown"];

pub fn is_markdown_path(p: &std::path::Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| MARKDOWN_EXTS.contains(&e.to_ascii_lowercase().as_str()))
}

/// A file Delupad edits where it is, by the one list of what it opens
/// (`shown::LIBRARY_FILES`): Markdown. `Store::open_local` keeps a 本机文件 as
/// Markdown only: a DocxXML page's file is named by its title and its links and
/// pictures are read from the library, a 数据库 is found by its place there, and a
/// 画板 keeps its pictures there, so those are not opened in place.
pub fn opens_here(p: &std::path::Path) -> bool {
    p.file_name()
        .and_then(|n| n.to_str())
        .and_then(delu_doc::shown::kind_of_name)
        .is_some_and(|(kind, markdown)| kind.is_doc() && markdown)
}

impl Workspace {
    /// 打开文件…: pick Markdown files and open them in place. Not on Android (no key or menu
    /// reaches it there): its picker answers with a copy, and a copy must never pass for the
    /// file itself. Importing is how a file comes in there (`Workspace::open_import`).
    pub fn open_file_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.row_menu = None;
        let extensions = Some(
            MARKDOWN_EXTS
                .iter()
                .map(|e| SharedString::from(*e))
                .collect(),
        );
        // Opened where they are: a file picked here is read from where it lives, never copied.
        let picked = crate::picked::paths(
            PathPromptOptions {
                files: true,
                directories: false,
                multiple: true,
                prompt: Some(tr("打开", "Open").into()),
                extensions,
                directory: None,
                message: None,
            },
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let Some(picked) = picked.await else { return };
            let _ = this.update_in(cx, |w, window, cx| {
                if let Some(problem) = picked.problem() {
                    w.show_toast_kind(ToastKind::Error, &problem, cx);
                }
                w.open_paths(picked.paths(), window, cx)
            });
        })
        .detach();
    }

    /// Open Markdown files and folders where they are: a file outside the top-level
    /// folders in a window of its own, one inside them here; anything else is imported as before.
    pub fn open_paths(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        let (dirs, files): (Vec<PathBuf>, Vec<PathBuf>) =
            paths.iter().cloned().partition(|p| p.fs_is_dir());
        let (md, other): (Vec<PathBuf>, Vec<PathBuf>) =
            files.into_iter().partition(|p| is_markdown_path(p));
        if !other.is_empty() {
            self.import_paths(&other, None, true, window, cx);
        }
        if !dirs.is_empty() {
            self.add_folders(&dirs, window, cx);
        }
        let (mut last, mut failed) = (None, false);
        for p in &md {
            match self.store.open_local(p) {
                Ok(id) => last = Some(id),
                Err(e) => {
                    failed = true;
                    self.show_toast_with(
                        crate::design::Toast::new(
                            ToastKind::Error,
                            tr("打开文件失败", "Opening the file failed"),
                        )
                        .description(crate::settings::diagnostic(&e.to_string())),
                        cx,
                    );
                }
            }
        }
        self.entries.set(self.store.list());
        self.sort();
        let outside = last
            .as_ref()
            .is_some_and(|id| self.entries.iter().any(|e| e.id == *id && e.meta.local()));
        // Opened unseen for these files (#523): with nothing but files from outside the library it
        // closes once theirs is up; anything it should show (a library page, a folder, an import, a
        // failure's message) brings it into view.
        let unseen = std::mem::take(&mut self.for_files);
        let close = (unseen && outside && !failed && dirs.is_empty() && other.is_empty())
            .then(|| window.window_handle());
        if unseen && close.is_none() && !crate::devtools::scripted() {
            window.activate_window();
        }
        if let Some(id) = last {
            if outside {
                // This window is being updated: the others are looked through once it is done.
                let (opener, note) = (self.opener(window), self.store.key(&id));
                cx.defer(move |cx| {
                    // The unseen window may show this page itself (the last one read, reopened):
                    // it is going, so the page gets a window of its own regardless.
                    if close.is_some() {
                        crate::quick_note::open_document(Some(note), opener, cx)
                    } else {
                        crate::quick_note::show_document(note, opener, cx)
                    }
                    if let Some(h) = close {
                        let _ = h.update(cx, |_, window, _| window.remove_window());
                    }
                });
            } else {
                self.open(&id, window, cx);
            }
        }
        cx.notify();
    }

    /// An attachment Delupad edits (`opens_here`): opened where it is like
    /// 打开文件…, in a window of its own, or the window already showing it.
    pub(crate) fn open_in_own_window(
        &mut self,
        path: &std::path::Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.store.open_local(path) {
            Ok(id) => {
                self.entries.set(self.store.list());
                self.sort();
                // This window is being updated: the others are looked through once it is done.
                let (opener, note) = (self.opener(window), self.store.key(&id));
                cx.defer(move |cx| crate::quick_note::show_document(note, opener, cx));
            }
            Err(e) => self.show_toast_with(
                crate::design::Toast::new(
                    ToastKind::Error,
                    tr("打开文件失败", "Opening the file failed"),
                )
                .description(crate::settings::diagnostic(&e.to_string())),
                cx,
            ),
        }
        cx.notify();
    }

    /// A `delu://` link another program handed over (`delu open`): what it names is
    /// shown here, or a toast says why not. Links only navigate (`delu_doc::app_url`).
    pub(crate) fn open_link(&mut self, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        use delu_doc::app_url::Target;
        crate::logging::write(&format!("link {url}"));
        let missing = |w: &mut Self, msg: &str, cx: &mut Context<Self>| {
            w.show_toast_kind(ToastKind::Error, msg, cx);
            cx.notify();
        };
        match Target::parse(url) {
            Err(e) => missing(
                self,
                &crate::localized_format!("无法打开链接：{}", "Could not open the link: {}", e),
                cx,
            ),
            Ok(Target::Doc { top, doc, block }) => {
                // The folder the link names while it has the note, else the only one with the id.
                let named = top
                    .map(|top| EntryKey::new(&top, &doc))
                    .filter(|key| self.entry_at(key).is_some());
                let rows = match named {
                    Some(key) => vec![key],
                    None => self.rows_named(&doc),
                };
                let note = |k: &EntryKey| self.entry_at(k).is_some_and(|e| e.meta.folder.is_none());
                let row = match rows.as_slice() {
                    [one] if note(one) => one.clone(),
                    many if many.len() > 1 => return self.say_which_folder(many, cx),
                    _ => {
                        return missing(
                            self,
                            tr(
                                "找不到这篇文档：它可能已被移走或删除，或者所在的文件夹不在侧栏里",
                                "Note not found: it may have been moved or deleted, or its folder isn't in the sidebar",
                            ),
                            cx,
                        );
                    }
                };
                if !self.try_open_entry(&row, window, cx) {
                    return;
                }
                let Some(block) = block else { return };
                let found = self.editor.clone().and_then(|ed| {
                    ed.update(cx, |e, cx| {
                        let id = delu_doc::block_ref::locate(&e.core.doc, &block)?;
                        e.scroll_to_block(id, cx);
                        e.core.select_block(id);
                        Some(())
                    })
                });
                if found.is_none() {
                    missing(
                        self,
                        tr(
                            "已打开文档，但找不到那个块：文档可能已经改过",
                            "Opened the note, but the block wasn't found: the note may have changed",
                        ),
                        cx,
                    )
                }
            }
            Ok(Target::Folder { top, folder }) => {
                if !self.store.shown_tops().iter().any(|r| r.0 == top) {
                    return missing(
                        self,
                        tr(
                            "找不到这个文件夹：它不在侧栏里",
                            "Folder not found: it isn't in the sidebar",
                        ),
                        cx,
                    );
                }
                let key = match folder {
                    Some(id)
                        if self
                            .entry_at(&EntryKey::new(&top, &id))
                            .is_some_and(|e| e.meta.folder.is_some()) =>
                    {
                        EntryKey::new(&top, &id)
                    }
                    Some(_) => {
                        return missing(
                            self,
                            tr(
                                "找不到这个文件夹：它可能已被移走或删除",
                                "Folder not found: it may have been moved or deleted",
                            ),
                            cx,
                        );
                    }
                    None => EntryKey::new(&top, &crate::shared_store::top_row(&top)),
                };
                self.open_folder(&key, window, cx);
            }
            Ok(Target::Trash) => self.show_view(crate::app::View::Trash, cx),
        }
    }

    /// A relative link (`[周报](../工作/周报.md)`, `[报告](附件/报告.pdf)`,
    /// `[[page]]`): a document of the library, or a Markdown file, opens
    /// here; any other file opens in its app, and a folder, or a file that
    /// would run a program, shows in the Finder.
    pub(crate) fn open_relative(&mut self, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = self
            .current
            .as_deref()
            .and_then(|id| self.store.file_path(&self.store.key(id)))
        else {
            return;
        };
        // A move may have just rewritten the link on disk.
        let url = &self
            .follow_moved_links(cx)
            .and_then(|m| m.url(url))
            .unwrap_or_else(|| url.to_string());
        let wiki = url.strip_prefix("delu-wiki:");
        let (path, anchor) = match wiki {
            // `[[page]]`, looked up across the vault the way Obsidian does.
            Some(raw) => {
                let (name, anchor) = crate::markdown::wiki_parts(raw);
                let vault = crate::markdown::wiki_vault(
                    &source,
                    self.store.folder_dir(None).as_deref(),
                    &self.store.top_dirs(),
                );
                (
                    crate::markdown::resolve_wiki(name, &source, &vault).unwrap_or_default(),
                    anchor.to_string(),
                )
            }
            None => {
                let (name, anchor) = url.split_once('#').unwrap_or((url, ""));
                let name = crate::markdown::percent_decode(name);
                let Some(dir) = source.parent() else { return };
                (
                    if name.is_empty() {
                        source.clone()
                    } else {
                        dir.join(&name)
                    },
                    crate::markdown::percent_decode(anchor),
                )
            }
        };
        let Some(path) = path.fs_canonicalize().ok().filter(|p| p.fs_exists()) else {
            self.show_toast_kind(
                ToastKind::Error,
                tr("文件已移走或删除", "The file was moved or deleted"),
                cx,
            );
            return;
        };
        // A folder of the library (a Markdown page's `@` mention of one, #471) opens as its page.
        let folder = path
            .fs_is_dir()
            .then(|| {
                self.entries
                    .iter()
                    .find(|e| {
                        e.meta.folder.is_some()
                            && self
                                .store
                                .folder_dir(Some(&e.key()))
                                .and_then(|d| d.fs_canonicalize().ok())
                                .is_some_and(|d| d == path)
                    })
                    .map(Entry::key)
            })
            .flatten();
        if let Some(key) = folder {
            self.open_folder(&key, window, cx);
            return;
        }
        let existing = self
            .entries
            .iter()
            .find(|e| {
                self.store.file_path(&e.key()).is_some_and(|p| {
                    p.file_name() == path.file_name()
                        && p.fs_canonicalize().is_ok_and(|p| p == path)
                })
            })
            .map(Entry::key);
        if existing.is_none() && !(is_markdown_path(&path) && path.fs_is_file()) {
            if path.fs_is_file() && !runs_program(&path) {
                cx.open_with_system(&path);
            } else {
                cx.reveal_path(&path);
            }
            return;
        }
        let id = match existing {
            Some(key) => {
                self.store.choose(&key);
                Some(key.id().to_string())
            }
            None => self.store.open_local(&path).ok(),
        };
        let Some(id) = id else { return };
        self.entries.set(self.store.list());
        self.sort();
        if self.try_open(&id, window, cx)
            && !anchor.is_empty()
            && let Some(ed) = &self.editor
        {
            ed.update(cx, |e, cx| {
                if let Some(id) = crate::markdown::find_heading(&e.core.doc, &anchor) {
                    e.scroll_to_block(id, cx);
                }
            });
        }
    }
}

/// A `delu://` link (`delu_doc::app_url`), as the system hands it over.
#[cfg(not(target_family = "wasm"))]
fn is_link(s: &str) -> bool {
    s.get(..delu_doc::app_url::SCHEME.len() + 3)
        .is_some_and(|p| p.eq_ignore_ascii_case(&format!("{}://", delu_doc::app_url::SCHEME)))
}

/// Opening it with the system would run something (an app, a script, an
/// installer, a help file, a disc image): a link in a note someone sent must
/// not, so only known document types open with the system and everything
/// else only shows in the Finder (A07-08). A deny list kept missing the next
/// Windows handler type (`.chm`, `.msc`, `.appx`, `.iso`, …).
pub(crate) fn runs_program(p: &std::path::Path) -> bool {
    const DOC: &[&str] = &[
        "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", "rtf", "txt",
        "md", "markdown", "html", "htm", "xhtml", "xml", "csv", "tsv", "json", "yaml", "yml",
        "toml", "png", "jpg", "jpeg", "gif", "webp", "svg", "bmp", "ico", "tif", "tiff", "heic",
        "heif", "avif", "mp3", "wav", "flac", "ogg", "m4a", "mp4", "mov", "mkv", "avi", "webm",
        "mpeg", "mpg", "zip", "tar", "gz", "bz2", "xz", "7z", "rar", "epub", "mobi",
    ];
    let document = p
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| DOC.contains(&e.to_ascii_lowercase().as_str()));
    if !document {
        return true;
    }
    // Linux runs a file marked executable whatever its name.
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        if std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0) {
            return true;
        }
    }
    false
}

/// Files the system asked us to open (Finder's Open With, a double-click,
/// the command line), and `delu://` links (`delu open`), waiting for a main window.
#[derive(Clone)]
pub struct Incoming {
    queue: std::rc::Rc<std::cell::RefCell<(Vec<PathBuf>, Vec<String>)>>,
    /// Wakes [`Self::deliver`] when something is pushed; `deliver` takes it once. No timer: a
    /// still app with no files waiting sleeps.
    rx: std::rc::Rc<std::cell::RefCell<Option<futures::channel::mpsc::UnboundedReceiver<()>>>>,
    /// The web has no file opens to push; only the native build reads it.
    #[cfg_attr(
        target_family = "wasm",
        allow(dead_code, reason = "the web has no file opens to push")
    )]
    tx: futures::channel::mpsc::UnboundedSender<()>,
}

impl Default for Incoming {
    fn default() -> Self {
        let (tx, rx) = futures::channel::mpsc::unbounded();
        Self {
            queue: std::rc::Rc::default(),
            rx: std::rc::Rc::new(std::cell::RefCell::new(Some(rx))),
            tx,
        }
    }
}

impl Incoming {
    /// Markdown files, folders and links named on the command line (Windows and Linux
    /// "Open with", and a link the system starts the app with there; the Linux desktop
    /// entry's `%U` hands files over as `file://` links).
    #[cfg(not(target_family = "wasm"))]
    pub fn from_args() -> Self {
        let me = Self::default();
        let (links, paths): (Vec<String>, Vec<String>) = std::env::args_os()
            .skip(1)
            .filter_map(|a| a.into_string().ok())
            .partition(|a| is_link(a) || a.starts_with("file://"));
        me.push_urls(links);
        me.queue.borrow_mut().0.extend(
            paths
                .into_iter()
                .map(PathBuf::from)
                .filter(|p| (is_markdown_path(p) && p.fs_is_file()) || p.fs_is_dir()),
        );
        me
    }

    #[cfg(not(target_family = "wasm"))]
    pub fn push_urls(&self, urls: Vec<String>) {
        let (links, files): (Vec<String>, Vec<String>) = urls.into_iter().partition(|u| is_link(u));
        let paths = files
            .iter()
            .filter_map(|u| u.strip_prefix("file://"))
            .map(|p| PathBuf::from(crate::markdown::percent_decode(p.trim_end_matches('/'))));
        let mut q = self.queue.borrow_mut();
        q.0.extend(paths.filter(|p| is_markdown_path(p) || p.fs_is_dir()));
        q.1.extend(links);
        // The queue is the truth; this only wakes the delivery task.
        let _ = self.tx.unbounded_send(());
    }

    /// Only Markdown files wait (no folder, link or other file): they may need no main window (#523).
    pub fn only_markdown(&self) -> bool {
        let q = self.queue.borrow();
        !q.0.is_empty()
            && q.1.is_empty()
            && q.0.iter().all(|p| is_markdown_path(p) && !p.fs_is_dir())
    }

    /// Hand waiting files and links to the front main window, now and whenever more arrive.
    /// A link waits until the window has listed its folders: what it names may be in one.
    pub fn deliver(self, cx: &mut App) {
        let Some(mut rx) = self.rx.borrow_mut().take() else {
            return;
        };
        cx.spawn(async move |cx| {
            loop {
                let waiting = {
                    let q = self.queue.borrow();
                    !q.0.is_empty() || !q.1.is_empty()
                };
                if waiting {
                    cx.update(|cx| {
                        let target = cx
                            .active_window()
                            .and_then(|w| w.downcast::<Workspace>())
                            .or_else(|| {
                                cx.windows()
                                    .into_iter()
                                    .find_map(|w| w.downcast::<Workspace>())
                            });
                        // No window at all (each closed, the app still running): Markdown files get an
                        // unseen one to go through, anything else the main window (#523).
                        let Some(target) = target else {
                            if self.only_markdown() {
                                crate::open_main_window_for_files(crate::devtools::scripted(), cx)
                                    .detach()
                            } else {
                                crate::open_main_window(false, None, cx).detach()
                            }
                            return;
                        };
                        let paths = std::mem::take(&mut self.queue.borrow_mut().0);
                        let _ = target.update(cx, |w, window, cx| {
                            // a script never takes the keyboard or the front
                            if !w.for_files && !crate::devtools::scripted() {
                                window.activate_window();
                            }
                            if !paths.is_empty() {
                                w.open_paths(&paths, window, cx);
                            }
                            if w.store.loading() {
                                return;
                            }
                            for link in std::mem::take(&mut self.queue.borrow_mut().1) {
                                w.open_link(&link, window, cx);
                            }
                        });
                    });
                }
                // Sleep until a file or link arrives; nothing wakes while the queue is calm.
                if rx.next().await.is_none() {
                    break;
                }
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    /// The delivery task sleeps on the channel; a pushed file wakes it, with no timer behind it.
    #[test]
    fn a_pushed_file_wakes_delivery() {
        let incoming = super::Incoming::default();
        let mut rx = incoming.rx.borrow_mut().take().expect("its receiver");
        assert!(rx.try_recv().is_err(), "calm before a push");
        incoming.push_urls(vec!["file:///notes/a.md".into()]);
        assert!(rx.try_recv().is_ok(), "the push woke the delivery task");
    }

    /// #523: started for Markdown files alone, the main window can stay unseen; a folder, a link or
    /// another file needs it.
    #[test]
    fn only_markdown_files_need_no_main_window() {
        let dir = delu_doc::test_dir::test_dir("incoming");
        let q = |paths: &[&str], links: &[&str]| {
            let i = super::Incoming::default();
            i.queue.borrow_mut().0.extend(paths.iter().map(|p| {
                if p.is_empty() {
                    dir.clone()
                } else {
                    std::path::PathBuf::from(p)
                }
            }));
            i.queue
                .borrow_mut()
                .1
                .extend(links.iter().map(|l| l.to_string()));
            i.only_markdown()
        };
        assert!(q(&["/notes/a.md", "/notes/b.markdown"], &[]));
        assert!(!q(&[], &[]));
        assert!(
            !q(&["/notes/a.md", ""], &[]),
            "a folder goes to the main window"
        );
        assert!(!q(&["/notes/a.md"], &["delu://open?path=x"]));
        assert!(!q(&["/notes/a.pdf"], &[]));
    }

    #[test]
    fn programs_only_show() {
        for p in [
            "a/报告.pdf",
            "幻灯片.PPTX",
            "页.html",
            "表.xlsx",
            "图.png",
            "歌.mp3",
            "包.zip",
        ] {
            assert!(!super::runs_program(std::path::Path::new(p)), "{p}");
        }
        for p in [
            "安装.pkg",
            "x.command",
            "run.SH",
            "a.app",
            "setup.exe",
            "无扩展名",
            // Handler types a deny list kept missing (A07-08).
            "payload.chm",
            "tool.msc",
            "x.application",
            "x.gadget",
            "x.settingcontent-ms",
            "x.library-ms",
            "x.scf",
            "x.ws",
            "x.xll",
            "x.appx",
            "x.appxbundle",
            "x.iso",
            "x.img",
            "x.vhd",
            "x.vhdx",
            "x.ps1",
            "x.py",
        ] {
            assert!(super::runs_program(std::path::Path::new(p)), "{p}");
        }
    }

    /// Only Markdown is edited where it is; the list is `shown::LIBRARY_FILES`.
    #[test]
    fn markdown_opens_here() {
        for p in [
            "a/会议记录.md",
            ".assets/files/x/notes.MD",
            "b.markdown",
            "c.mdown",
        ] {
            assert!(super::opens_here(std::path::Path::new(p)), "{p}");
        }
        for p in [
            "报告.pdf",
            "页.xml",
            "图.excalidraw",
            "表.sqlite",
            "幻灯片.pptx",
            "a.txt",
            ".md",
            "无扩展名",
        ] {
            assert!(!super::opens_here(std::path::Path::new(p)), "{p}");
        }
        for (ext, _, markdown) in delu_doc::shown::LIBRARY_FILES {
            assert_eq!(
                super::opens_here(std::path::Path::new(&format!("x.{ext}"))),
                markdown,
                "{ext}"
            );
        }
    }
}
