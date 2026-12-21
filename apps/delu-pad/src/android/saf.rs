//! The shared-folder vault mode (BRIEF section 4, "Android files"): a folder the user picked with
//! the Storage Access Framework, mirrored into the app's storage and rescanned whenever the app
//! opens, because SAF trees cannot be watched. Java does the content-resolver work
//! (platforms/android/.../Saf.java, called through MainActivity); `delu_sync::shared::plan` decides what
//! to copy; this file walks the mirror and carries the plan out. Nothing is overwritten when both
//! sides changed: the shared version lands beside the note as a conflict copy.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use delu_sync::shared::{Action, Manifest, Stamp, plan};

use super::mirror::{self, Listed, confined};
use crate::picked::Staged;
use gpui_platform_android::{android_app, java_string_to_rust, with_activity};
use jni::{
    Env, jni_sig, jni_str,
    objects::{JObject, JValue},
};

/// What a rescan did, for the log and the toast.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Report {
    pub pulled: usize,
    pub pushed: usize,
    pub removed: usize,
    pub conflicts: usize,
    pub failed: usize,
}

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

/// The shared folder's files. An error when the provider could not be read (Java returns null),
/// so a failed listing is never taken for an empty folder.
fn list(tree: &str) -> Result<BTreeMap<String, Listed>> {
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

fn bool_call(method: &'static str, tree: &str, a: &str, b: Option<&str>) -> bool {
    let run = || {
        call(|env, act| {
            let args: Vec<&str> = [Some(tree), Some(a), b].into_iter().flatten().collect();
            let r = str_call(env, act, &args, |env, act, s| {
                let vals: Vec<JValue> = s.iter().map(JValue::Object).collect();
                match (method, vals.len()) {
                ("safPull", 3) => env.call_method(act, jni_str!("safPull"), jni_sig!((t: "java.lang.String", d: "java.lang.String", f: "java.lang.String") -> bool), &vals),
                ("safPush", 3) => env.call_method(act, jni_str!("safPush"), jni_sig!((t: "java.lang.String", r: "java.lang.String", f: "java.lang.String") -> bool), &vals),
                _ => env.call_method(act, jni_str!("safRemove"), jni_sig!((t: "java.lang.String", d: "java.lang.String") -> bool), &vals),
            }.context(method)
            })?;
            Ok(r.z()?)
        })
    };
    run().unwrap_or_else(|e| {
        log::warn!("android: {method}: {e:#}");
        false
    })
}

/// Every file under `root` that belongs to the shared folder, by relative path.
fn scan_local(root: &Path) -> BTreeMap<String, Stamp> {
    fn walk(dir: &Path, rel: &str, out: &mut BTreeMap<String, Stamp>) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            // The app's own data (`.delu/`: index, History, Trash, per-device state), git's
            // data and half-written copies stay out of the shared folder (M2): the name is one
            // path component, so it is compared as such, never as a joined path.
            if matches!(name.as_str(), ".delu" | ".git") || name.ends_with(".delu-part") {
                continue;
            }
            let Ok(meta) = e.metadata() else { continue };
            let path = format!("{rel}{name}");
            if meta.is_dir() {
                walk(&e.path(), &format!("{path}/"), out);
            } else if meta.is_file() {
                out.insert(path, stamp(&meta));
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, "", &mut out);
    out
}

fn stamp(meta: &std::fs::Metadata) -> Stamp {
    let ms = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(0));
    Stamp::new(ms, meta.len())
}

/// Brings the mirror and the shared folder together. Safe to run again: a settled folder does nothing.
pub(crate) fn rescan(tree: &str, mirror: &Path, manifest_file: &Path) -> Result<Report> {
    let remote = list(tree)?;
    let mut manifest = std::fs::read_to_string(manifest_file)
        .map(|t| Manifest::parse(&t))
        .unwrap_or_default();
    if !mirror::listing_trusted(remote.len(), manifest.len()) {
        bail!(
            "the shared folder listed no files while {} are synced; nothing changed",
            manifest.len()
        );
    }
    std::fs::create_dir_all(mirror).context("create mirror")?;
    let local = scan_local(mirror);
    let remote_stamps: BTreeMap<String, Stamp> =
        remote.iter().map(|(k, v)| (k.clone(), v.stamp)).collect();
    let actions = plan(&remote_stamps, &local, &manifest);
    let mut rep = Report::default();
    let record = |manifest: &mut Manifest, rel: &str, at: &Path| {
        let l = std::fs::metadata(at).map(|m| stamp(&m));
        if let (Some(r), Ok(l)) = (remote_stamps.get(rel), l) {
            manifest.set(rel, *r, l);
        }
    };
    let mut pushed = Vec::new();
    for action in actions {
        let rel = match &action {
            Action::Pull(r)
            | Action::Push(r)
            | Action::DeleteLocal(r)
            | Action::DeleteRemote(r)
            | Action::Conflict(r) => r.clone(),
            other => {
                log::warn!("android: unknown shared action {other:?}");
                continue;
            }
        };
        // Every path the plan names comes from the provider or the manifest: use it only inside the mirror.
        let Some(at) = confined(mirror, &rel) else {
            rep.failed += 1;
            continue;
        };
        match action {
            Action::Pull(_) => {
                let Some(r) = remote.get(&rel) else { continue };
                if bool_call("safPull", tree, &r.doc_id, Some(&at.to_string_lossy())) {
                    rep.pulled += 1;
                    record(&mut manifest, &rel, &at);
                } else {
                    rep.failed += 1;
                }
            }
            Action::Push(_) => {
                if bool_call("safPush", tree, &rel, Some(&at.to_string_lossy())) {
                    pushed.push((rel, at));
                } else {
                    rep.failed += 1;
                }
            }
            Action::DeleteLocal(_) => {
                if std::fs::remove_file(&at).is_ok() {
                    rep.removed += 1;
                    manifest.remove(&rel);
                } else {
                    rep.failed += 1;
                }
            }
            Action::DeleteRemote(_) => {
                if let Some(r) = remote.get(&rel) {
                    if bool_call("safRemove", tree, &r.doc_id, None) {
                        rep.removed += 1;
                        manifest.remove(&rel);
                    } else {
                        rep.failed += 1;
                    }
                }
            }
            Action::Conflict(_) => {
                let Some(r) = remote.get(&rel) else { continue };
                let copy_rel =
                    delu_sync::conflict_copy_name(&rel, "shared folder", &mirror::today());
                let Some(copy) = confined(mirror, &copy_rel) else {
                    rep.failed += 1;
                    continue;
                };
                if !bool_call("safPull", tree, &r.doc_id, Some(&copy.to_string_lossy())) {
                    rep.failed += 1;
                    continue;
                }
                // Both sides hold the same bytes (a lost manifest, or the same edit made twice):
                // nothing to choose between, so no copy.
                let same = matches!(
                    (std::fs::read(&copy), std::fs::read(&at)),
                    (Ok(a), Ok(b)) if a == b
                );
                if same {
                    let _ = std::fs::remove_file(&copy);
                } else {
                    // Both versions are now local; the shared note is left as it is until the user keeps one.
                    rep.conflicts += 1;
                }
                record(&mut manifest, &rel, &at);
            }
            _ => {}
        }
    }
    if !pushed.is_empty() {
        // The provider stamps each document itself: read the shared side once, after every push,
        // and record a push only when the shared copy holds all of the file.
        let now = list(tree).unwrap_or_default();
        for (rel, src) in pushed {
            match (now.get(&rel), std::fs::metadata(&src)) {
                (Some(r), Ok(m)) if r.stamp.size == m.len() => {
                    rep.pushed += 1;
                    manifest.set(rel.as_str(), r.stamp, stamp(&m));
                }
                _ => rep.failed += 1,
            }
        }
    }
    mirror::write_atomic(manifest_file, manifest.to_string().as_bytes())
        .context("write manifest")?;
    Ok(rep)
}

#[cfg(test)]
mod tests {
    /// M2: the mirror scan never lists the app's own `.delu/` tree (or git
    /// data, or push temps), so none of it is ever pushed to the shared
    /// folder where tidying it there would read back as local deletions
    /// of History and Trash.
    #[test]
    fn scan_local_never_lists_the_apps_own_data() {
        let dir = std::env::temp_dir().join(format!("delu-saf-scan-{}", uuid::Uuid::new_v4()));
        for (rel, text) in [
            ("Note.md", "note"),
            ("pic.png", "pic"),
            (".delu/library/history/x.md", "history"),
            (".delu/library/trash/y.md", "trash"),
            (".delu/library/index.json", "{}"),
            ("sub/.delu/z.md", "nested"),
            (".git/config", "git"),
            ("draft.md.delu-part", "part"),
        ] {
            let path = dir.join(rel);
            std::fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
            std::fs::write(&path, text).expect("file");
        }
        let found = super::scan_local(&dir);
        let keys: Vec<&String> = found.keys().collect();
        assert_eq!(keys, vec!["Note.md", "pic.png"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
