//! Picking files in: the one owner of "a file came in from the system picker", as `save` is for
//! going out.
//!
//! Every caller that picks files (import, pictures, attachments, an SSH key) asks [`files`] and
//! reads the answer's [`Picked::paths`] as plain files:
//!
//! 1. On a desktop the picker answers with paths and they pass through as they are.
//! 2. On Android the picker (`ACTION_OPEN_DOCUMENT`) answers with `content://` documents, not
//!    paths. Each is copied, byte for byte and off the UI thread, to a file under the app's
//!    temporary folder with the document's real display name, one folder to a file so two
//!    documents of the same name both arrive (`Saf.stage`). The original is only read. No storage
//!    permission is needed: the picker's answer is the grant
//!    (<https://developer.android.com/training/data-storage/shared/documents-files#open>).
//! 3. The staged files go when the [`Picked`] is dropped, so a caller keeps it until the files
//!    are used (an import hands it to the task that reads them).
//!
//! A file that cannot be read, or is over the size the caller allows, is not an error that stops
//! the rest: it is named in [`Picked::problem`], which the caller shows, and the other files
//! come in. A picker that could not open is that too; cancelling is `None`: nothing happens.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use anyhow::Result;
use gpui::{App, PathPromptOptions};

/// What copying one picked document to a file came to.
#[derive(Debug, PartialEq, Eq)]
#[cfg_attr(
    not(any(test, target_os = "android")),
    allow(
        dead_code,
        reason = "only the Android document copy builds these; the tests stand in for it"
    )
)]
pub(crate) enum Staged {
    /// Whole, under the display name the provider gave it.
    Named(String),
    /// Over the size the caller allows (its display name).
    TooBig(String),
    /// The provider could not give the document (its display name).
    Unreadable(String),
}

/// Files the picker answered with, as plain files.
#[derive(Debug)]
pub(crate) struct Picked {
    files: Vec<PathBuf>,
    problems: Vec<String>,
    /// The folder the staged files are in (Android), removed with this.
    staged: Option<PathBuf>,
}

impl Picked {
    /// The files to read, in the order they were picked.
    pub(crate) fn paths(&self) -> &[PathBuf] {
        &self.files
    }

    /// What went wrong, in one short plain line, or `None` when every file came in.
    pub(crate) fn problem(&self) -> Option<String> {
        (!self.problems.is_empty()).then(|| self.problems.join(crate::settings::tr("；", "; ")))
    }

    fn of(files: Vec<PathBuf>) -> Self {
        Self {
            files,
            problems: Vec::new(),
            staged: None,
        }
    }

    fn failed(problem: String) -> Self {
        Self {
            files: Vec::new(),
            problems: vec![problem],
            staged: None,
        }
    }
}

impl Drop for Picked {
    /// Staged files never outlive their use, whether it worked, failed or never started.
    fn drop(&mut self) {
        if let Some(dir) = &self.staged {
            let _ = delu_doc::vfs::remove_dir_all(dir);
        }
    }
}

/// Whether the picker's answer is a document to copy rather than a path.
fn document(path: &Path) -> Option<&str> {
    path.to_str().filter(|s| s.starts_with("content://"))
}

/// What the person sees when the picker could not open.
pub(crate) fn not_opened() -> &'static str {
    crate::settings::tr("无法打开文件选择窗口", "Couldn't open the file picker")
}

fn too_big(name: &str) -> String {
    crate::localized_format!("「{}」太大了", "“{}” is too big", name)
}

fn unreadable(name: &str) -> String {
    crate::localized_format!("无法读取「{}」", "Couldn't read “{}”", name)
}

/// Copies one document to a file; only Android has documents.
#[cfg(target_os = "android")]
fn stage_document(document: &str, dest: &Path, max: u64) -> Result<Staged> {
    crate::android::stage_document(document, dest, max)
}

#[cfg(not(target_os = "android"))]
fn stage_document(_document: &str, _dest: &Path, _max: u64) -> Result<Staged> {
    Err(anyhow::anyhow!("a document can only be read on Android"))
}

/// The folder staged files go under, new for each pick.
fn new_staging_dir() -> Result<PathBuf> {
    static STAGED: AtomicU32 = AtomicU32::new(0);
    let dir = delu_doc::vfs::temp_dir().join(format!(
        "delu-pick-{}-{}",
        delu_doc::vfs::process_id(),
        STAGED.fetch_add(1, Ordering::Relaxed)
    ));
    delu_doc::vfs::create_dir_all(&dir)?;
    Ok(dir)
}

/// `answer` as plain files: paths stay, each document is copied with `stage` (at most `max`
/// bytes) into a folder of its own, named by its display name made one plain file name.
fn resolve(
    answer: Vec<PathBuf>,
    max: u64,
    stage: &dyn Fn(&str, &Path, u64) -> Result<Staged>,
) -> Picked {
    let mut picked = Picked::of(Vec::new());
    for (i, path) in answer.into_iter().enumerate() {
        let Some(doc) = document(&path) else {
            picked.files.push(path);
            continue;
        };
        let root = match &picked.staged {
            Some(root) => root.clone(),
            None => match new_staging_dir() {
                Ok(root) => picked.staged.insert(root).clone(),
                Err(e) => {
                    log::warn!("picked: no folder to copy into: {e:#}");
                    picked
                        .problems
                        .push(unreadable(crate::settings::tr("文件", "file")));
                    continue;
                }
            },
        };
        let slot = root.join(i.to_string());
        let part = slot.join("picked.part");
        let staged = delu_doc::vfs::create_dir_all(&slot)
            .map_err(anyhow::Error::from)
            .and_then(|()| stage(doc, &part, max));
        match staged {
            Ok(Staged::Named(name)) => {
                let name = crate::save::file_name(&name);
                let to = slot.join(&name);
                match delu_doc::vfs::rename(&part, &to) {
                    Ok(()) => picked.files.push(to),
                    Err(e) => {
                        log::warn!("picked: cannot name the copy: {e}");
                        picked.problems.push(unreadable(&name));
                    }
                }
            }
            Ok(Staged::TooBig(name)) => picked
                .problems
                .push(too_big(&crate::save::file_name(&name))),
            Ok(Staged::Unreadable(name)) => {
                picked
                    .problems
                    .push(unreadable(&crate::save::file_name(&name)));
            }
            Err(e) => {
                log::warn!("picked: cannot copy a document: {e:#}");
                picked
                    .problems
                    .push(unreadable(crate::settings::tr("文件", "file")));
            }
        }
    }
    picked
}

/// The system picker, or a scripted answer (`devtools`): what it answered with, as it
/// answered (an Android document is still a `content://` text), `None` when the person backed
/// out or the picker went away with the app, and a pick holding only a problem when the picker
/// could not open: an error is shown, never dropped.
fn ask(options: PathPromptOptions, cx: &mut App) -> impl Future<Output = Option<Picked>> + use<> {
    let scripted = crate::devtools::take_pick();
    let prompt = scripted.is_none().then(|| cx.prompt_for_paths(options));
    async move {
        let answer = match (prompt, scripted) {
            (Some(prompt), _) => match prompt.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Ok(None)) | Err(_) => return None,
                Ok(Err(e)) => {
                    log::warn!("picked: the picker failed: {e:#}");
                    return Some(Picked::failed(not_opened().to_owned()));
                }
            },
            (None, Some(paths)) => paths,
            (None, None) => return None,
        };
        (!answer.is_empty()).then(|| Picked::of(answer))
    }
}

/// The system file picker: the files the person chose as plain files, `None` when they backed
/// out. A folder pick (`options.directories`) is left as answered, like [`paths`]. `max` is the most bytes the caller will read from one file: a bigger document is refused
/// before it is copied.
pub(crate) fn files(
    options: PathPromptOptions,
    max: u64,
    cx: &mut App,
) -> impl Future<Output = Option<Picked>> + use<> {
    let folders = options.directories && !options.files;
    let asked = ask(options, cx);
    let background = cx.background_executor().clone();
    async move {
        let mut picked = asked.await?;
        if folders || !picked.files.iter().any(|p| document(p).is_some()) {
            return Some(picked);
        }
        // Reading a document can wait on the provider (a cloud file downloads first).
        let answer = std::mem::take(&mut picked.files);
        Some(
            background
                .spawn(async move { resolve(answer, max, &stage_document) })
                .await,
        )
    }
}

/// The system picker's answer as it is, for a caller that uses what was picked where it is (a
/// folder, or a file opened in place on a desktop), never a copy. On Android a folder tree comes
/// back as a `content://` text that `android::resolve_picked` mirrors.
pub(crate) fn paths(
    options: PathPromptOptions,
    cx: &mut App,
) -> impl Future<Output = Option<Picked>> + use<> {
    ask(options, cx)
}

#[cfg(target_os = "android")]
impl Picked {
    /// The same pick with its paths replaced (a folder tree resolved to its mirror).
    pub(crate) fn map(mut self, f: impl FnOnce(Vec<PathBuf>) -> Vec<PathBuf>) -> Self {
        self.files = f(std::mem::take(&mut self.files));
        self
    }
}

#[cfg(test)]
mod tests {
    use anyhow::anyhow;

    use super::*;
    use std::cell::RefCell;

    /// A provider holding `docs`: (uri, display name, bytes).
    fn provider<'a>(
        docs: &'a [(&'a str, &'a str, &'a [u8])],
    ) -> impl Fn(&str, &Path, u64) -> Result<Staged> + 'a {
        move |uri, dest, max| {
            let Some((_, name, bytes)) = docs.iter().find(|d| d.0 == uri) else {
                return Err(anyhow!("no such document"));
            };
            if *name == "unreadable.md" {
                return Ok(Staged::Unreadable((*name).to_owned()));
            }
            if bytes.len() as u64 > max {
                return Ok(Staged::TooBig((*name).to_owned()));
            }
            delu_doc::vfs::write(dest, bytes)?;
            Ok(Staged::Named((*name).to_owned()))
        }
    }

    #[test]
    fn a_path_passes_through_untouched() {
        let stage = |_: &str, _: &Path, _: u64| -> Result<Staged> { panic!("no document here") };
        let p = resolve(vec![PathBuf::from("/tmp/notes/a.md")], 10, &stage);
        assert_eq!(p.paths(), [PathBuf::from("/tmp/notes/a.md")]);
        assert!(p.problem().is_none());
    }

    #[test]
    fn documents_come_in_byte_for_byte_under_their_own_names() {
        let docs: [(&str, &str, &[u8]); 2] = [
            (
                "content://p/1",
                "Plan note.md",
                b"# Plan\xC2\xA0note\r\n\x00end",
            ),
            (
                "content://p/2",
                "notes.txt",
                "caf\u{e9} \u{4f60}\u{597d}\u{a0}x".as_bytes(),
            ),
        ];
        let p = resolve(
            vec!["content://p/1".into(), "content://p/2".into()],
            1 << 20,
            &provider(&docs),
        );
        assert!(p.problem().is_none());
        let names: Vec<_> = p
            .paths()
            .iter()
            .map(|f| f.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["Plan note.md", "notes.txt"]);
        assert_eq!(delu_doc::vfs::read(&p.paths()[0]).unwrap(), docs[0].2);
        assert_eq!(delu_doc::vfs::read(&p.paths()[1]).unwrap(), docs[1].2);
    }

    #[test]
    fn two_documents_of_one_name_both_arrive() {
        let docs: [(&str, &str, &[u8]); 2] = [
            ("content://a/1", "same.md", b"one"),
            ("content://b/1", "same.md", b"two"),
        ];
        let p = resolve(
            vec!["content://a/1".into(), "content://b/1".into()],
            100,
            &provider(&docs),
        );
        assert_eq!(p.paths().len(), 2);
        assert_ne!(p.paths()[0], p.paths()[1]);
        assert_eq!(delu_doc::vfs::read(&p.paths()[0]).unwrap(), b"one");
        assert_eq!(delu_doc::vfs::read(&p.paths()[1]).unwrap(), b"two");
    }

    #[test]
    fn a_name_with_path_parts_is_one_plain_name_inside_the_staging_folder() {
        let docs: [(&str, &str, &[u8]); 2] = [
            ("content://p/1", "../../etc/evil.md", b"x"),
            ("content://p/2", "..", b"y"),
        ];
        let p = resolve(
            vec!["content://p/1".into(), "content://p/2".into()],
            100,
            &provider(&docs),
        );
        let root = p.staged.clone().unwrap();
        for f in p.paths() {
            assert!(f.starts_with(&root), "{f:?} escaped {root:?}");
        }
        assert_eq!(p.paths()[0].file_name().unwrap(), "evil.md");
        assert_eq!(p.paths()[1].file_name().unwrap(), "file");
    }

    #[test]
    fn the_staged_files_go_when_the_pick_is_dropped() {
        let docs: [(&str, &str, &[u8]); 1] = [("content://p/1", "a.md", b"x")];
        let p = resolve(vec!["content://p/1".into()], 100, &provider(&docs));
        let (file, root) = (p.paths()[0].clone(), p.staged.clone().unwrap());
        assert!(file.is_file());
        drop(p);
        assert!(!root.exists());
    }

    #[test]
    fn a_file_too_big_or_unreadable_is_named_and_the_rest_come_in() {
        let docs: [(&str, &str, &[u8]); 3] = [
            ("content://p/1", "big.md", &[0; 50]),
            ("content://p/2", "unreadable.md", b"x"),
            ("content://p/3", "ok.md", b"fine"),
        ];
        let p = resolve(
            vec![
                "content://p/1".into(),
                "content://p/2".into(),
                "content://p/3".into(),
                "content://p/404".into(),
            ],
            10,
            &provider(&docs),
        );
        assert_eq!(p.paths().len(), 1);
        assert_eq!(p.paths()[0].file_name().unwrap(), "ok.md");
        let problem = p.problem().unwrap();
        assert!(problem.contains("“big.md” is too big"), "{problem}");
        assert!(
            problem.contains("Couldn't read “unreadable.md”"),
            "{problem}"
        );
        assert_eq!(problem.matches("Couldn't read").count(), 2, "{problem}");
    }

    #[test]
    fn a_failed_pick_leaves_no_staged_folder_behind() {
        let docs: [(&str, &str, &[u8]); 1] = [("content://p/1", "big.md", &[0; 50])];
        let p = resolve(vec!["content://p/1".into()], 10, &provider(&docs));
        let root = p.staged.clone().unwrap();
        assert!(p.paths().is_empty());
        drop(p);
        assert!(!root.exists());
    }

    #[test]
    fn a_staging_error_is_a_problem_not_a_panic() {
        let seen = RefCell::new(0);
        let stage = |_: &str, _: &Path, _: u64| -> Result<Staged> {
            *seen.borrow_mut() += 1;
            Err(anyhow!("the activity is gone"))
        };
        let p = resolve(vec!["content://p/1".into()], 10, &stage);
        assert_eq!(*seen.borrow(), 1);
        assert!(p.paths().is_empty());
        assert!(p.problem().unwrap().contains("Couldn't read"));
    }

    #[test]
    fn a_picker_that_could_not_open_says_so() {
        let p = Picked::failed(not_opened().to_owned());
        assert!(p.paths().is_empty());
        assert_eq!(
            p.problem().as_deref(),
            Some("Couldn't open the file picker")
        );
    }
}
