//! Saving a file out of the app: the one owner of "where does this file go".
//!
//! Every save (Export Markdown, a downloaded attachment or picture, the Delu Sync recovery key,
//! a PDF) asks the system for a place, writes the file, then hands it over:
//!
//! 1. [`ask`] shows the system save screen (macOS and Windows panels, Linux portal, Android's
//!    `ACTION_CREATE_DOCUMENT`) with a suggested name, or takes a scripted answer.
//! 2. The caller writes to [`Place::local`]: the chosen path itself on a desktop, a file in the
//!    app's own temporary folder on Android, because the save screen answers there with a
//!    `content://` document, not a path. The writing code is the same on every platform, so the
//!    bytes are too. It writes that file and nothing else: no temporary file, folder or picture
//!    beside it. A sandboxed Mac app is granted the one file the person chose, not its folder
//!    (<https://developer.apple.com/documentation/security/app-sandbox>, "user-selected files"),
//!    so a sibling is refused ("Operation not permitted"). Anything made on the way goes in the
//!    app's own temporary folder.
//! 3. [`Place::finish`] puts a staged file into the document (Android), hands it to the browser
//!    as a download (web, which has no save screen) or does nothing. It says what was saved, or
//!    why not: an error is shown to the person, never dropped.
//!
//! A save screen makes one file on every platform, so a note with its pictures and attachments is
//! one zip ([`zip`]). The other way, picking a folder to write into, would not work for
//! most places a person saves to: since Android 11 the system refuses a folder pick on the
//! Downloads folder and on the storage root
//! (<https://developer.android.com/training/data-storage/shared/documents-files#document-tree-access-restrictions>),
//! and a persisted tree grant per export would crowd out the shared-folder vault's.
//!
//! <https://developer.android.com/training/data-storage/shared/documents-files#create>

pub(crate) mod zip;

/// The web's answer in place of a save screen's: stage the file, then download it.
const DOWNLOAD: &str = "download:";

use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use anyhow::{Context as _, Result, anyhow};
use delu_doc::vfs::PathExt as _;
use gpui::App;

/// What `ask` tells a caller to do with the file.
#[derive(Debug)]
pub(crate) struct Place {
    local: PathBuf,
    /// Where the staged file goes: the `content://` document, or [`DOWNLOAD`]. `None` when
    /// `local` is the file the person chose.
    document: Option<String>,
}

impl Place {
    /// Where to write the file.
    pub(crate) fn local(&self) -> &Path {
        &self.local
    }

    /// A place at `path` itself, as a desktop's save screen answers.
    #[cfg(test)]
    pub(crate) fn at(path: PathBuf) -> Self {
        Self {
            local: path,
            document: None,
        }
    }

    /// `local`, to change: a caller that adds an extension the panel let the person drop
    /// (PDF). Only a file chosen on a desktop is changed that way; a staged file is named by us.
    pub(crate) fn local_mut(&mut self) -> &mut PathBuf {
        &mut self.local
    }

    /// The chosen place for a file named `name`: staged under the app's temporary folder when
    /// the answer is a document or a download, else the path itself.
    fn from_answer(answer: PathBuf, name: &str) -> Result<Self> {
        let staged = |s: &&str| s.starts_with("content://") || *s == DOWNLOAD;
        let Some(document) = answer.to_str().filter(staged) else {
            return Ok(Self {
                local: answer,
                document: None,
            });
        };
        static STAGED: AtomicU32 = AtomicU32::new(0);
        let dir = delu_doc::vfs::temp_dir().join(format!(
            "delu-save-{}-{}",
            delu_doc::vfs::process_id(),
            STAGED.fetch_add(1, Ordering::Relaxed)
        ));
        delu_doc::vfs::create_dir_all(&dir).context("make the folder the file is written in")?;
        Ok(Self {
            local: dir.join(file_name(name)),
            document: Some(document.to_owned()),
        })
    }

    /// The file is written: it goes into the document it was staged for (Android), is downloaded
    /// (web) or stays where it is. The name it was saved under.
    pub(crate) fn finish(self) -> Result<String> {
        self.finish_with(fill_document)
    }

    fn finish_with(self, fill: impl FnOnce(&str, &Path) -> Result<String>) -> Result<String> {
        let Some(document) = self.document.as_deref() else {
            return Ok(self
                .local
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned()));
        };
        // (the web's files are in memory, where the OS's own check finds none)
        if !self.local.fs_is_file() {
            return Err(anyhow!("nothing was written to save"));
        }
        // Dropped with `self`: the staged file goes either way.
        fill(document, &self.local)
    }
}

impl Drop for Place {
    /// A staged file never outlives its save, whether it was handed over, failed or was dropped.
    fn drop(&mut self) {
        if self.document.is_some()
            && let Some(dir) = self.local.parent()
        {
            let _ = delu_doc::vfs::remove_dir_all(dir);
        }
    }
}

/// What the person sees when a file is saved.
pub(crate) fn saved(name: &str) -> String {
    crate::localized_format!("已保存「{}」", "Saved “{}”", name)
}

/// What the person sees when the save screen could not open (or answered with an error).
pub(crate) fn not_opened() -> &'static str {
    crate::settings::tr("无法打开保存窗口", "Couldn't open the save screen")
}

/// The file name in `name`, whatever separators it holds: one plain name, never a path part or a
/// control character (a provider's display name is not ours to trust). Shared with `picked`.
pub(crate) fn file_name(name: &str) -> String {
    let leaf = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let leaf: String = leaf.chars().filter(|c| !c.is_control()).collect();
    let leaf = leaf.trim();
    if leaf.is_empty() || leaf == "." || leaf == ".." {
        "file".to_owned()
    } else {
        leaf.to_owned()
    }
}

#[cfg(target_os = "android")]
fn fill_document(document: &str, staged: &Path) -> Result<String> {
    crate::android::save_to_document(document, staged)
}

/// The browser saves it under the staged file's name, in the person's downloads.
#[cfg(target_family = "wasm")]
fn fill_document(_document: &str, staged: &Path) -> Result<String> {
    let name = file_name(&staged.to_string_lossy());
    crate::web::download::download(&name, &delu_doc::vfs::read(staged)?)?;
    Ok(name)
}

#[cfg(not(any(target_os = "android", target_family = "wasm")))]
fn fill_document(_document: &str, _staged: &Path) -> Result<String> {
    Err(anyhow!("a document can only be saved to on Android"))
}

/// Where the save screen opens on a desktop: Downloads, else the home folder.
fn start_dir() -> PathBuf {
    dirs::download_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_default()
}

/// The save screen, suggesting `name`: the place the person chose, `None` when they backed
/// out, an error when the screen could not open or answered with one. A scripted answer
/// (`devtools`) takes its place without a screen, and so does a download on the web.
pub(crate) fn ask(name: &str, cx: &mut App) -> impl Future<Output = Result<Option<Place>>> + use<> {
    let scripted = crate::devtools::take_pick()
        .and_then(|p| p.into_iter().next())
        .or_else(|| cfg!(target_family = "wasm").then(|| PathBuf::from(DOWNLOAD)));
    let prompt = scripted
        .is_none()
        .then(|| cx.prompt_for_new_path(&start_dir(), Some(name)));
    let name = name.to_owned();
    async move {
        let answer = match (prompt, scripted) {
            (Some(prompt), _) => match prompt.await {
                Ok(answer) => answer?,
                // The screen went away with the app: nothing was chosen.
                Err(_) => None,
            },
            (None, scripted) => scripted,
        };
        answer
            .map(|path| Place::from_answer(path, &name))
            .transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chosen_path_is_written_as_it_is() {
        let place = Place::from_answer(PathBuf::from("/tmp/notes/Plan.md"), "Plan.md").unwrap();
        assert_eq!(place.local(), Path::new("/tmp/notes/Plan.md"));
        assert_eq!(place.finish().unwrap(), "Plan.md");
    }

    #[test]
    fn a_document_is_staged_under_the_suggested_name_and_filled_once() {
        let mut place =
            Place::from_answer(PathBuf::from("content://docs/doc/42"), "Spring plan.md").unwrap();
        let staged = place.local().to_path_buf();
        assert_eq!(staged.file_name().unwrap(), "Spring plan.md");
        assert!(staged.parent().unwrap().is_dir());
        // Nothing written yet: there is nothing to hand over.
        assert!(place.finish_with(|_, _| Ok("x".into())).is_err());
        place =
            Place::from_answer(PathBuf::from("content://docs/doc/42"), "Spring plan.md").unwrap();
        delu_doc::vfs::write(place.local(), "# Spring plan\n").unwrap();
        let dir = place.local().parent().unwrap().to_path_buf();
        let saved = place.finish_with(|document, file| {
            assert_eq!(document, "content://docs/doc/42");
            assert_eq!(
                delu_doc::vfs::read_to_string(file).unwrap(),
                "# Spring plan\n"
            );
            Ok("Spring plan (1).md".to_owned())
        });
        assert_eq!(saved.unwrap(), "Spring plan (1).md");
        // The staged file is gone once the save is over, handed over or not.
        assert!(!dir.exists());
    }

    #[test]
    fn a_download_is_staged_under_the_suggested_name() {
        let place = Place::from_answer(PathBuf::from(DOWNLOAD), "Spring plan.md").unwrap();
        let staged = place.local().to_path_buf();
        assert_eq!(staged.file_name().unwrap(), "Spring plan.md");
        delu_doc::vfs::write(&staged, "# Spring plan\n").unwrap();
        let saved = place.finish_with(|to, file| {
            assert_eq!((to, file), (DOWNLOAD, staged.as_path()));
            Ok("Spring plan.md".to_owned())
        });
        assert_eq!(saved.unwrap(), "Spring plan.md");
        assert!(!staged.exists());
    }

    #[test]
    fn a_failed_hand_over_is_an_error_and_leaves_no_staged_file() {
        let place = Place::from_answer(PathBuf::from("content://docs/doc/7"), "a.txt").unwrap();
        delu_doc::vfs::write(place.local(), "x").unwrap();
        let dir = place.local().parent().unwrap().to_path_buf();
        let saved = place.finish_with(|_, _| Err(anyhow!("the system could not write the file")));
        assert!(saved.unwrap_err().to_string().contains("could not write"));
        assert!(!dir.exists());
    }

    #[test]
    fn a_dropped_place_cleans_up() {
        let place = Place::from_answer(PathBuf::from("content://docs/doc/9"), "b.md").unwrap();
        let dir = place.local().parent().unwrap().to_path_buf();
        assert!(dir.is_dir());
        drop(place);
        assert!(!dir.exists());
    }

    #[test]
    fn the_staged_name_is_one_plain_file_name() {
        assert_eq!(file_name("a/b\\c.md"), "c.md");
        assert_eq!(file_name(""), "file");
        assert_eq!(file_name("../"), "file");
        assert_eq!(file_name(".."), "file");
        assert_eq!(file_name("a\u{0}b\n.md"), "ab.md");
    }
}
