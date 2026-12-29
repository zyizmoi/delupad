//! The shared-folder vault mode (BRIEF section 4, "Android files"): a folder the user picked with
//! the Storage Access Framework, mirrored into the app's storage. SAF trees cannot be watched, so the
//! folder is read when the app opens and when it comes and goes (`rescan`); the mirror can be, so
//! what changes in it is copied out as it changes (`write_back`). Java does the content-resolver work
//! (platforms/android/.../Saf.java, called through MainActivity); `delu_sync::shared` decides what
//! to copy and carries it out; this file is the phone it does that on. Where both sides hold other
//! text, one of them lands beside the note as a conflict copy, and a note another app deleted goes
//! to Delupad's Trash.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use delu_doc::shared_mirror;
use delu_doc::store::Store;
use delu_sync::shared::{self, Manifest, Phone, Sent, SharedFolder, Stamp, is_temp};

use super::mirror::{self, Listed, confined};
use crate::picked::Staged;
use gpui_platform_android::{android_app, java_string_to_rust, with_activity};
use jni::{
    Env, jni_sig, jni_str,
    objects::{JObject, JValue},
};

/// What a rescan or a write-back did, for the log.
pub(crate) use delu_sync::shared::Report;

fn call<R>(f: impl for<'l> FnOnce(&mut Env<'l>, &JObject<'l>) -> Result<R>) -> Result<R> {
    let app = android_app().context("no Android app")?;
    with_activity(&app, f)
}

fn str_call<'l>(
    env: &mut Env<'l>,
    act: &JObject<'l>,
    args: &[&str],
    run: impl FnOnce(&mut Env<'l>, &JObject<'l>, &[JObject<'l>]) -> Result<JValueOwned<'l>>,
) -> Result<JValueOwned<'l>> {
    let strings = args
        .iter()
        .map(|a| env.new_string(a).map(JObject::from))
        .collect::<Result<Vec<_>, _>>()
        .context("alloc strings")?;
    run(env, act, &strings)
}

type JValueOwned<'l> = jni::objects::JValueOwned<'l>;

/// The picked folder's display name.
pub(crate) fn name(tree: &str) -> Result<String> {
    call(|env, act| {
        let r = str_call(env, act, &[tree], |env, act, s| {
            env.call_method(
                act,
                jni_str!("safName"),
                jni_sig!((tree: "java.lang.String") -> "java.lang.String"),
                &[JValue::Object(&s[0])],
            )
            .context("safName")
        })?;
        java_string_to_rust(env, r.l()?)
    })
}

/// Makes `Documents/Delupad/notes` with no permission; false where the app may not.
pub(crate) fn make_notes_folder() -> bool {
    flag(jni_str!("safMakeNotesFolder"))
}

/// Android 8 to 10.
pub(crate) fn old_android() -> bool {
    flag(jni_str!("safOldAndroid"))
}

fn flag(method: &'static jni::strings::JNIStr) -> bool {
    call(|env, act| {
        Ok(env
            .call_method(act, method, jni_sig!(() -> bool), &[])
            .context("a folder question")?
            .z()?)
    })
    .inspect_err(|e| log::warn!("android: {e:#}"))
    .unwrap_or(false)
}

/// Where the next folder picker opens (`MainActivity.startActivityForResult`).
pub(crate) fn start_picker_at(uri: &str) {
    let done = call(|env, act| {
        str_call(env, act, &[uri], |env, act, s| {
            env.call_method(
                act,
                jni_str!("safStartAt"),
                jni_sig!((uri: "java.lang.String") -> void),
                &[JValue::Object(&s[0])],
            )
            .context("safStartAt")
        })
        .map(drop)
    });
    if let Err(e) = done {
        log::warn!("android: {e:#}");
    }
}

/// Whether the folder's own entry can still be asked for: false when access is gone or the
/// folder was moved.
pub(crate) fn reachable(tree: &str) -> bool {
    call(|env, act| {
        let r = str_call(env, act, &[tree], |env, act, s| {
            env.call_method(
                act,
                jni_str!("safReachable"),
                jni_sig!((tree: "java.lang.String") -> bool),
                &[JValue::Object(&s[0])],
            )
            .context("safReachable")
        })?;
        Ok(r.z()?)
    })
    .unwrap_or(false)
}

/// The changes of the mirror the folder does not hold; `None` when the mirror cannot be read.
pub(crate) fn pending(mirror: &Path) -> Option<usize> {
    let local = scan_local(mirror).ok().flatten()?;
    Some(read_manifest(mirror).pending(&local))
}

/// Drops the record of the last sync before a folder is chosen again (`Manifest::forgotten`).
pub(crate) fn forget(mirror: &Path) -> Result<()> {
    let record = mirror::record_path(mirror);
    if !record.exists() {
        return Ok(());
    }
    let local = scan_local(mirror)?.unwrap_or_default();
    let next = read_manifest(mirror).forgotten(&local);
    mirror::write_atomic(&record, next.to_string().as_bytes()).context("cannot keep the record")
}

/// The shared folder's files. An error when the provider could not be read (Java returns null),
/// so a failed listing is never taken for an empty folder.
pub(crate) fn list(tree: &str) -> Result<BTreeMap<String, Listed>> {
    let text = call(|env, act| {
        let r = str_call(env, act, &[tree], |env, act, s| {
            env.call_method(
                act,
                jni_str!("safList"),
                jni_sig!((tree: "java.lang.String") -> "java.lang.String"),
                &[JValue::Object(&s[0])],
            )
            .context("safList")
        })?;
        let obj = r.l()?;
        if obj.is_null() {
            bail!("the provider did not list the folder");
        }
        java_string_to_rust(env, obj)
    })?;
    let (listed, refused) = mirror::parse_listing(&text);
    if refused > 0 {
        log::warn!("android: skipped {refused} shared files whose names would leave the mirror");
    }
    Ok(listed)
}

/// Fills the document the system save screen made (`content://` URI) with the file at `src`, byte
/// for byte, and returns the name the provider gave it. An error when the write failed: Java has
/// then removed the empty document.
pub(crate) fn save(doc_uri: &str, src: &Path) -> Result<String> {
    let src = src.to_string_lossy();
    let named = call(|env, act| {
        let r = str_call(env, act, &[doc_uri, &src], |env, act, s| {
            env.call_method(
                act,
                jni_str!("safSave"),
                jni_sig!((doc: "java.lang.String", src: "java.lang.String") -> "java.lang.String"),
                &[JValue::Object(&s[0]), JValue::Object(&s[1])],
            )
            .context("safSave")
        })?;
        let obj = r.l()?;
        if obj.is_null() {
            return Ok(None);
        }
        java_string_to_rust(env, obj).map(Some)
    })?;
    named.context("the system could not write the file")
}

/// Copies the document the system file picker answered with (`content://` URI) to the file at
/// `dest`, byte for byte, refusing one over `max` bytes. Blocks on the provider (a cloud
/// file may download first): call it off the UI thread. The original is only read; no storage
/// permission is involved, the picker's answer is the grant
/// (<https://developer.android.com/training/data-storage/shared/documents-files#open>).
pub(crate) fn stage(doc_uri: &str, dest: &Path, max: u64) -> Result<Staged> {
    let dest = dest.to_string_lossy();
    let max = i64::try_from(max).unwrap_or(i64::MAX);
    let answer = call(|env, act| {
        let strings = [doc_uri, &dest]
            .iter()
            .map(|a| env.new_string(a).map(JObject::from))
            .collect::<Result<Vec<_>, _>>()
            .context("alloc strings")?;
        let r = env
            .call_method(
                act,
                jni_str!("safStage"),
                jni_sig!((doc: "java.lang.String", dest: "java.lang.String", max: long) -> "java.lang.String"),
                &[
                    JValue::Object(&strings[0]),
                    JValue::Object(&strings[1]),
                    JValue::Long(max),
                ],
            )
            .context("safStage")?;
        let obj = r.l()?;
        if obj.is_null() {
            return Ok(None);
        }
        java_string_to_rust(env, obj).map(Some)
    })?;
    let (verdict, name) = answer
        .as_deref()
        .and_then(|a| a.split_once('\t'))
        .unwrap_or(("read", ""));
    let name = name.to_owned();
    Ok(match verdict {
        "ok" => Staged::Named(name),
        "big" => Staged::TooBig(name),
        _ => Staged::Unreadable(name),
    })
}

fn pull(tree: &str, doc_id: &str, dest: &str) -> bool {
    let run = || {
        call(|env, act| {
            let r = str_call(env, act, &[tree, doc_id, dest], |env, act, s| {
                env.call_method(
                    act,
                    jni_str!("safPull"),
                    jni_sig!((t: "java.lang.String", d: "java.lang.String", f: "java.lang.String") -> bool),
                    &[
                        JValue::Object(&s[0]),
                        JValue::Object(&s[1]),
                        JValue::Object(&s[2]),
                    ],
                )
                .context("safPull")
            })?;
            Ok(r.z()?)
        })
    };
    run().unwrap_or_else(|e| {
        log::warn!("android: safPull: {e:#}");
        false
    })
}

/// A stamp as Java takes it: a size of -1 means the folder should hold no such file.
fn jstamp(stamp: Option<Stamp>) -> (i64, i64) {
    let long = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
    stamp.map_or((0, -1), |s| (long(s.mtime_ms), long(s.size)))
}

/// One picked folder and its mirror.
struct Tree<'a> {
    tree: &'a str,
    mirror: &'a Path,
    /// The provider's id of each file the last listing named.
    docs: BTreeMap<String, String>,
    /// The mirror as a library, opened for the first file that goes to the Trash or History.
    library: Option<Store>,
}

impl<'a> Tree<'a> {
    fn new(tree: &'a str, mirror: &'a Path) -> Self {
        Self {
            tree,
            mirror,
            docs: BTreeMap::new(),
            library: None,
        }
    }

    fn library(&mut self) -> Option<&mut Store> {
        if self.library.is_none() {
            // Beside the window's own library on this folder: recovery copies stay for it.
            self.library = Store::open_for_tools(self.mirror.to_path_buf())
                .inspect_err(|e| log::warn!("android: cannot open a mirror's library: {e:#}"))
                .ok();
        }
        self.library.as_mut()
    }
}

impl SharedFolder for Tree<'_> {
    fn send(&mut self, rel: &str, over: Option<Stamp>) -> Sent {
        let Some(src) = confined(self.mirror, rel) else {
            return Sent::Failed;
        };
        let (modified, size) = jstamp(over);
        let run = || {
            call(|env, act| {
                let r = str_call(
                    env,
                    act,
                    &[self.tree, rel, &src.to_string_lossy()],
                    |env, act, s| {
                        env.call_method(
                        act,
                        jni_str!("safPush"),
                        jni_sig!((t: "java.lang.String", r: "java.lang.String", f: "java.lang.String", modified: long, size: long) -> "java.lang.String"),
                        &[
                            JValue::Object(&s[0]),
                            JValue::Object(&s[1]),
                            JValue::Object(&s[2]),
                            JValue::Long(modified),
                            JValue::Long(size),
                        ],
                    )
                    .context("safPush")
                    },
                )?;
                let obj = r.l()?;
                if obj.is_null() {
                    return Ok(None);
                }
                java_string_to_rust(env, obj).map(Some)
            })
        };
        match run() {
            Ok(Some(answer)) if answer == "kept" => Sent::Kept,
            Ok(Some(answer)) => answer
                .split_once('\t')
                .and_then(|(m, s)| Some(Sent::Landed(Stamp::new(m.parse().ok()?, s.parse().ok()?))))
                .unwrap_or(Sent::Failed),
            Ok(None) => Sent::Failed,
            Err(e) => {
                log::warn!("android: safPush: {e:#}");
                Sent::Failed
            }
        }
    }

    fn remove(&mut self, rel: &str, over: Stamp) -> bool {
        let (modified, size) = jstamp(Some(over));
        let run = || {
            call(|env, act| {
                let r = str_call(env, act, &[self.tree, rel], |env, act, s| {
                    env.call_method(
                        act,
                        jni_str!("safRemove"),
                        jni_sig!((t: "java.lang.String", r: "java.lang.String", modified: long, size: long) -> bool),
                        &[
                            JValue::Object(&s[0]),
                            JValue::Object(&s[1]),
                            JValue::Long(modified),
                            JValue::Long(size),
                        ],
                    )
                    .context("safRemove")
                })?;
                Ok(r.z()?)
            })
        };
        run().unwrap_or_else(|e| {
            log::warn!("android: safRemove: {e:#}");
            false
        })
    }

    fn keep(&mut self, manifest: &Manifest) -> bool {
        mirror::write_atomic(
            &mirror::record_path(self.mirror),
            manifest.to_string().as_bytes(),
        )
        .inspect_err(|e| log::warn!("android: cannot keep the shared folder's record: {e}"))
        .is_ok()
    }
}

impl Phone for Tree<'_> {
    fn stamp(&mut self, rel: &str) -> Option<Stamp> {
        stamp_of(&confined(self.mirror, rel)?)
    }

    fn fetch(&mut self, rel: &str, to: &str) -> Option<Stamp> {
        let at = confined(self.mirror, to)?;
        let doc = self.docs.get(rel)?;
        pull(self.tree, doc, &at.to_string_lossy())
            .then(|| stamp_of(&at))
            .flatten()
    }

    fn place(&mut self, from: &str, to: &str, over: Option<Stamp>) -> bool {
        let (Some(from), Some(at)) = (confined(self.mirror, from), confined(self.mirror, to))
        else {
            return false;
        };
        // Looked at right before the rename: a save may have landed since the scan.
        stamp_of(&at) == over && std::fs::rename(from, at).is_ok()
    }

    fn copy(&mut self, rel: &str, to: &str) -> Option<Stamp> {
        let (from, at) = (confined(self.mirror, rel)?, confined(self.mirror, to)?);
        mirror::copy_new(&from, &at)
            .inspect_err(|e| log::warn!("android: cannot copy a note: {e}"))
            .ok()?;
        stamp_of(&at)
    }

    fn remember(&mut self, rel: &str) -> bool {
        self.library().is_some_and(|library| {
            library
                .keep_file(rel)
                .inspect_err(|e| log::warn!("android: cannot keep a note in History: {e:#}"))
                .is_ok()
        })
    }

    fn same(&mut self, a: &str, b: &str) -> bool {
        let read = |rel| std::fs::read(confined(self.mirror, rel)?).ok();
        read(a).is_some_and(|a| Some(a) == read(b))
    }

    fn discard(&mut self, rel: &str) {
        if let Some(at) = confined(self.mirror, rel) {
            let _ = std::fs::remove_file(at);
        }
    }

    fn trash(&mut self, rels: &[&str]) -> Vec<bool> {
        let Some(library) = self.library() else {
            return vec![false; rels.len()];
        };
        let (gone, result) = library.trash_files(rels);
        if let Err(e) = result {
            log::warn!("android: cannot move a file to Trash: {e:#}");
        }
        gone
    }
}

fn stamp_of(path: &Path) -> Option<Stamp> {
    shared_mirror::stamp(path).map(|(ms, size)| Stamp::new(ms, size))
}

/// The mirror's files by relative path; `None` when there is no mirror. An error when any part
/// of it cannot be read, so that nothing is taken for deleted.
fn scan_local(root: &Path) -> Result<Option<BTreeMap<String, Stamp>>> {
    let files = shared_mirror::files(root, is_temp).context("cannot read the mirror")?;
    Ok(files.map(|files| {
        files
            .into_iter()
            .map(|(rel, (ms, size))| (rel, Stamp::new(ms, size)))
            .collect()
    }))
}

fn read_manifest(mirror: &Path) -> Manifest {
    std::fs::read_to_string(mirror::record_path(mirror))
        .map(|t| Manifest::parse(&t))
        .unwrap_or_default()
}

/// Copies what changed in the mirror out to the shared folder (`shared::write_back`). The folder is
/// not listed, and with nothing changed it is not asked anything and nothing is written.
pub(crate) fn write_back(tree: &str, mirror: &Path) -> Result<Report> {
    // A mirror that is not there says nothing about what the user deleted.
    let Some(local) = scan_local(mirror)? else {
        return Ok(Report::default());
    };
    let done = shared::write_back(
        &mut Tree::new(tree, mirror),
        &local,
        &mut read_manifest(mirror),
    );
    Ok(Report {
        pushed: done.sent,
        removed: done.removed,
        kept: done.kept,
        failed: done.failed,
        ..Report::default()
    })
}

/// Brings the mirror and the shared folder together. Safe to run again: a settled folder does nothing.
pub(crate) fn rescan(tree: &str, mirror: &Path) -> Result<Report> {
    let listed = list(tree)?;
    let remote: BTreeMap<String, Stamp> =
        listed.iter().map(|(k, v)| (k.clone(), v.stamp)).collect();
    let mut folder = Tree::new(tree, mirror);
    folder.docs = listed.into_iter().map(|(k, v)| (k, v.doc_id)).collect();
    // A mirror that is not there has no record either: a first sync.
    let local = scan_local(mirror)?.unwrap_or_default();
    let done = shared::rescan(
        &mut folder,
        &remote,
        &local,
        &mut read_manifest(mirror),
        &mirror::today(),
    )?;
    // An empty folder has its mirror too: the app opens it.
    std::fs::create_dir_all(mirror).context("create mirror")?;
    Ok(done)
}
