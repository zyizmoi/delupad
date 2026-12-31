//! A new person's notes on a phone (docs/spec/android-notes-folder.md): the words of the first
//! page and of the line above a note, and what the app knows about a folder it could not write.
//! The plain rules live here so the host test run checks them; what needs Android is
//! `crate::android::phone`, which a computer never calls.
#![cfg_attr(
    not(target_os = "android"),
    allow(
        dead_code,
        reason = "the phone's rules: the tests run them on a computer, android/phone.rs calls them"
    )
)]

use std::collections::BTreeMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use futures::channel::mpsc;
use gpui::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    PathPromptOptions, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use crate::app::Workspace;
use crate::settings::tr;

#[cfg(target_os = "android")]
pub(crate) use crate::android::phone as platform;

/// A computer has no picker of this kind and no folder to mirror.
#[cfg(not(target_os = "android"))]
pub(crate) mod platform {
    use super::{LinkError, Opened};
    use std::path::{Path, PathBuf};

    pub(crate) fn make_notes_folder() -> bool {
        false
    }
    pub(crate) fn old_android() -> bool {
        false
    }
    pub(crate) fn start_picker_at(_: &str) {}
    pub(crate) fn open(_: &str, _: impl FnOnce(usize)) -> Result<Opened, LinkError> {
        Err(LinkError::Unreadable)
    }
    pub(crate) fn link(_: &Path, _: &str) -> Result<(), LinkError> {
        Err(LinkError::Unreadable)
    }
    pub(crate) fn retry() {}
    pub(crate) fn inside_library() -> PathBuf {
        crate::store::Store::default_dir()
    }
    pub(crate) fn folder_place(_: &Path) -> Option<String> {
        None
    }
}

/// Whether this is the phone app.
pub(crate) fn on_phone() -> bool {
    cfg!(target_os = "android")
}

/// Where the folder picker opens: the notes folder the app made, or Documents.
pub(crate) const NOTES_START: &str = "content://com.android.externalstorage.documents/document/primary%3ADocuments%2FDelupad%2Fnotes";
pub(crate) const DOCUMENTS_START: &str =
    "content://com.android.externalstorage.documents/document/primary%3ADocuments";

/// The library the app keeps in its own storage from the first launch on, or `None` for a new
/// person, who is asked first. Someone who has one (`Demo`) starts as before, and builds that
/// ship the demo fill one as a computer does.
pub(crate) fn first_library(files: &Path, ships_demo: bool) -> Option<PathBuf> {
    let demo = files.join("Demo");
    (ships_demo || demo.exists()).then_some(demo)
}

/// Where "Keep notes inside Delupad" puts them. It is under the mirrors, so the sidebar does not
/// rename it and it can be given a folder later where it stands.
pub(crate) fn inside_dir(files: &Path) -> PathBuf {
    files.join("shared").join("inside").join("Notes")
}

/// A folder just chosen for a new library, its mirror not yet synced: an empty one, as listed,
/// starts on the tutorial note, as a new folder does on a computer. The tour's id when it went in.
pub(crate) fn start_folder(mirror: &Path, listed: usize) -> anyhow::Result<Option<String>> {
    if listed > 0 {
        return Ok(None);
    }
    #[cfg(not(target_family = "wasm"))]
    {
        crate::welcome::seed_tutorial(mirror)
    }
    #[cfg(target_family = "wasm")]
    {
        let _ = mirror;
        Ok(None)
    }
}

/// `path` with its links followed, to compare two names of one folder: a library's path is kept
/// so, and Android's own name for the app's folder is a link.
pub(crate) fn real(path: &Path) -> PathBuf {
    use delu_doc::vfs::PathExt as _;
    path.fs_canonicalize()
        .unwrap_or_else(|_| path.to_path_buf())
}

/// A folder's place as the Files app names it ("Documents/Delupad/notes"), when the tree URI is
/// the phone's own storage and says it.
pub(crate) fn tree_words(tree: &str) -> Option<String> {
    let id = tree.strip_prefix("content://com.android.externalstorage.documents/tree/")?;
    let mut bytes = Vec::with_capacity(id.len());
    let mut rest = id.as_bytes();
    while let Some((&b, tail)) = rest.split_first() {
        let hex = (b == b'%')
            .then(|| tail.get(..2))
            .flatten()
            .and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        match hex {
            Some(decoded) => {
                bytes.push(decoded);
                rest = tail.get(2..).unwrap_or_default();
            }
            None => {
                bytes.push(b);
                rest = tail;
            }
        }
    }
    let id = String::from_utf8(bytes).ok()?;
    let (_, path) = id.split_once(':')?;
    (!path.is_empty()).then(|| path.to_owned())
}

/// A folder chosen on the first page, copied in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Opened {
    pub mirror: PathBuf,
    /// The tutorial note's id, when the folder was empty and got it.
    pub tour: Option<String>,
}

/// Why a chosen folder was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LinkError {
    /// It could not be listed or written to: never read as empty.
    Unreadable,
    /// Another library has it.
    Taken,
}

impl LinkError {
    pub(crate) fn words(self) -> &'static str {
        match self {
            Self::Unreadable => tr(
                "Delupad 无法读取该文件夹。",
                "Delupad couldn't read that folder.",
            ),
            Self::Taken => tr(
                "另一个文档库已在使用该文件夹。",
                "Another library already uses that folder.",
            ),
        }
    }
}

/// What the person is told about a folder their changes did not reach.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Trouble {
    /// A write failed; this many changes are still to go.
    NotSent(usize),
    /// The folder cannot be reached: access is gone, or it was moved.
    Unreachable(usize),
}

/// What to tell after a run over a folder. `reached` is `None` when the run had nothing to ask
/// it; `pending` is counted from the mirror and the record of the last sync.
pub(crate) fn trouble_after(
    before: Option<Trouble>,
    reached: Option<bool>,
    failed: usize,
    pending: usize,
) -> Option<Trouble> {
    match (reached, before) {
        (Some(false), _) | (None, Some(Trouble::Unreachable(_))) => {
            Some(Trouble::Unreachable(pending))
        }
        (Some(true), _) if failed > 0 && pending > 0 => Some(Trouble::NotSent(pending)),
        (None, Some(Trouble::NotSent(_))) if pending > 0 => Some(Trouble::NotSent(pending)),
        _ => None,
    }
}

impl Trouble {
    /// The line above a note; `folder` is the folder's place or name.
    pub(crate) fn words(self, folder: &str) -> String {
        match self {
            Self::NotSent(1) => tr(
                "有 1 处更改尚未写入你的文件夹。它安全地保存在 Delupad 内。",
                "1 change is not in your folder yet. It is safe inside Delupad.",
            )
            .to_owned(),
            Self::NotSent(n) => crate::localized_format!(
                "有 {} 处更改尚未写入你的文件夹。它们安全地保存在 Delupad 内。",
                "{} changes are not in your folder yet. They are safe inside Delupad.",
                n
            ),
            Self::Unreachable(0) => {
                crate::localized_format!("Delupad 无法访问 {}。", "Delupad can't reach {}.", folder)
            }
            Self::Unreachable(1) => crate::localized_format!(
                "Delupad 无法访问 {}。有 1 处更改只保存在 Delupad 内。",
                "Delupad can't reach {}. 1 change is only inside Delupad.",
                folder
            ),
            Self::Unreachable(n) => crate::localized_format!(
                "Delupad 无法访问 {}。有 {} 处更改只保存在 Delupad 内。",
                "Delupad can't reach {}. {} changes are only inside Delupad.",
                folder,
                n
            ),
        }
    }
}

/// The folders in trouble, by mirror, with the name each is told by.
static TROUBLE: Mutex<BTreeMap<PathBuf, (Trouble, String)>> = Mutex::new(BTreeMap::new());
/// Wakes the app when that changes: the runs are on threads of their own.
static CHANGED: Mutex<Option<mpsc::UnboundedSender<()>>> = Mutex::new(None);

pub(crate) fn changes() -> mpsc::UnboundedReceiver<()> {
    let (tx, rx) = mpsc::unbounded();
    *CHANGED.lock().unwrap_or_else(PoisonError::into_inner) = Some(tx);
    rx
}

/// What a run over `mirror`'s folder came to (`trouble_after`).
pub(crate) fn report(
    mirror: &Path,
    folder: &str,
    reached: Option<bool>,
    failed: usize,
    pending: usize,
) {
    let mut all = TROUBLE.lock().unwrap_or_else(PoisonError::into_inner);
    let mirror = real(mirror);
    let before = all.get(&mirror).map(|(t, _)| *t);
    let after = trouble_after(before, reached, failed, pending);
    if after == before {
        return;
    }
    match after {
        Some(t) => all.insert(mirror, (t, folder.to_owned())),
        None => all.remove(&mirror),
    };
    drop(all);
    if let Some(tx) = &*CHANGED.lock().unwrap_or_else(PoisonError::into_inner) {
        let _ = tx.unbounded_send(());
    }
}

pub(crate) fn trouble(mirror: &Path) -> Option<(Trouble, String)> {
    TROUBLE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&real(mirror))
        .cloned()
}

/// The system folder picker: one tree, not mirrored yet.
pub(crate) fn pick_tree(
    cx: &mut App,
) -> impl Future<Output = Option<crate::picked::Picked>> + use<> {
    crate::picked::paths(
        PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
            extensions: None,
            directory: None,
            message: None,
        },
        cx,
    )
}

/// The `content://` tree the picker answered with.
pub(crate) fn tree_of(picked: &crate::picked::Picked) -> Option<String> {
    picked.paths().first()?.to_str().map(str::to_owned)
}

impl Workspace {
    /// The line about the folder of the note in front, if there is one to draw.
    pub(crate) fn folder_line_up(&self) -> bool {
        self.view == crate::app::View::Doc
            && (self.inside_line || trouble(&crate::store::Store::active_dir()).is_some())
    }

    pub(crate) fn folder_line(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.folder_line_up() {
            return None;
        }
        let phone = crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact;
        let dir = crate::store::Store::active_dir();
        let found = trouble(&dir);
        let (text, button, choose) = match &found {
            Some((t @ Trouble::NotSent(_), folder)) => {
                (t.words(folder), tr("重试", "Try again"), false)
            }
            Some((t, folder)) => (t.words(folder), tr("选择文件夹", "Choose the folder"), true),
            None => (
                tr(
                    "你的笔记保存在 Delupad 内。删除应用会一并删除它们。",
                    "Your notes are inside Delupad. Removing the app deletes them.",
                )
                .to_owned(),
                tr("选择一个文件夹", "Choose a folder"),
                true,
            ),
        };
        let new = found.is_none();
        let dir = if found.is_some() {
            dir
        } else {
            platform::inside_library()
        };
        let mut strip = crate::delu_sync::notice::banner_strip(phone)
            .id("folder-line")
            .debug_selector(|| "folder-line".into())
            // A sentence, not a status word: the strip grows with it.
            .h_auto()
            .min_h(px(if phone { 56. } else { 36. }))
            .py(px(8.))
            .flex_wrap()
            .child(div().flex_1().min_w(px(180.)).child(text))
            .child(crate::design::focus::focusable(
                crate::delu_sync::notice::banner_button(
                    "folder-line-act",
                    button,
                    if phone { 32. } else { 24. },
                )
                .on_click(cx.listener(move |w, _, window, cx| {
                    if choose {
                        w.choose_folder_for(dir.clone(), new, window, cx);
                    } else {
                        platform::retry();
                    }
                })),
                6.,
            ));
        if found.is_none() {
            strip = strip.child(crate::design::focus::focusable(
                crate::delu_sync::notice::banner_button(
                    "folder-line-hide",
                    "\u{d7}",
                    if phone { 32. } else { 24. },
                )
                .aria_label(tr("隐藏此行", "Hide this line"))
                .on_click(cx.listener(|w, _, _, cx| {
                    w.inside_line = false;
                    cx.notify();
                })),
                6.,
            ));
        }
        Some(strip.into_any_element())
    }

    /// Gives the library whose mirror is `mirror` the folder the person picks now. Notes that never
    /// had one are offered `Documents/Delupad/notes`, as on the first page; one that was lost is
    /// looked for from Documents.
    fn choose_folder_for(
        &mut self,
        mirror: PathBuf,
        new: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        platform::start_picker_at(if new && platform::make_notes_folder() {
            NOTES_START
        } else {
            DOCUMENTS_START
        });
        let asked = pick_tree(cx);
        let bg = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            let Some(picked) = asked.await else { return };
            let Some(tree) = tree_of(&picked) else {
                let _ = this.update(cx, |w, cx| {
                    if let Some(problem) = picked.problem() {
                        w.show_toast_kind(crate::ui::ToastKind::Error, &problem, cx);
                    }
                });
                return;
            };
            let linked = bg
                .spawn(async move { platform::link(&mirror, &tree) })
                .await;
            let _ = this.update(cx, |w, cx| {
                match linked {
                    Ok(()) => w.inside_line = false,
                    Err(e) => w.show_toast_kind(crate::ui::ToastKind::Error, e.words(), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_someone_with_a_library_or_a_demo_build_starts_with_one() {
        let files = delu_doc::test_dir::test_dir("delu-first-library");
        assert_eq!(first_library(&files, false), None);
        assert_eq!(first_library(&files, true), Some(files.join("Demo")));
        std::fs::create_dir(files.join("Demo")).unwrap();
        assert_eq!(first_library(&files, false), Some(files.join("Demo")));
    }

    #[test]
    fn an_empty_folder_gets_the_tutorial_and_one_with_files_does_not() {
        let base = delu_doc::test_dir::test_dir("delu-start-folder");
        let full = base.join("full");
        assert_eq!(start_folder(&full, 214).unwrap(), None);
        assert!(!full.exists(), "nothing is written beside a folder's notes");
        let empty = base.join("empty");
        assert!(start_folder(&empty, 0).unwrap().is_some());
        let went = delu_doc::shared_mirror::files(&empty, |_| false)
            .unwrap()
            .unwrap();
        assert!(went.keys().any(|k| k.ends_with(".md")), "{went:?}");
    }

    #[test]
    fn a_folder_reads_as_the_files_app_names_it() {
        let tree = NOTES_START.replace("/document/", "/tree/");
        assert_eq!(
            tree_words(&tree).as_deref(),
            Some("Documents/Delupad/notes")
        );
        assert_eq!(
            tree_words("content://com.android.externalstorage.documents/tree/primary%3A"),
            None
        );
        assert_eq!(tree_words("content://drive/tree/abc"), None);
    }

    #[test]
    fn a_failure_is_told_until_the_folder_has_everything() {
        use Trouble::{NotSent, Unreachable};
        // A save waiting for its turn is no failure.
        assert_eq!(trouble_after(None, None, 0, 1), None);
        assert_eq!(trouble_after(None, Some(true), 1, 3), Some(NotSent(3)));
        assert_eq!(
            trouble_after(Some(NotSent(3)), None, 0, 4),
            Some(NotSent(4))
        );
        assert_eq!(trouble_after(Some(NotSent(3)), Some(true), 0, 0), None);
        // Access gone is told with nothing to send too, until a run reaches the folder.
        assert_eq!(trouble_after(None, Some(false), 0, 0), Some(Unreachable(0)));
        assert_eq!(
            trouble_after(Some(Unreachable(0)), None, 0, 2),
            Some(Unreachable(2))
        );
        assert_eq!(trouble_after(Some(Unreachable(2)), Some(true), 0, 0), None);
    }
}
