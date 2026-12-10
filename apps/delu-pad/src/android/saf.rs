//! The shared-folder vault mode (BRIEF section 4, "Android files"): a folder the user picked with
//! the Storage Access Framework, mirrored into the app's storage and rescanned whenever the app
//! opens, because SAF trees cannot be watched. Java does the content-resolver work
//! (platforms/android/.../Saf.java, called through MainActivity); `delu_sync::shared::plan` decides what
//! to copy; this file walks the mirror and carries the plan out. Nothing is overwritten when both
//! sides changed: the shared version lands beside the note as a conflict copy.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use delu_sync::shared::{Action, Manifest, Stamp, plan};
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

/// One file in the shared folder.
struct Remote {
    doc_id: String,
    stamp: Stamp,
}

/// The mirror's folder and manifest for a tree, under the app's files directory.
pub(crate) fn mirror_paths(files: &Path, tree: &str, name: &str) -> (PathBuf, PathBuf) {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let tag = tree.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    let base = files.join("shared");
    (
        base.join(format!("{safe}")),
        base.join(format!(".{tag:016x}.manifest")),
    )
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

fn list(tree: &str) -> Result<BTreeMap<String, Remote>> {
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
        java_string_to_rust(env, r.l()?)
    })?;
    Ok(text
        .lines()
        .filter_map(|l| {
            let mut it = l.split('\t');
            let (rel, id, m, s) = (it.next()?, it.next()?, it.next()?, it.next()?);
            Some((
                rel.to_owned(),
                Remote {
                    doc_id: id.to_owned(),
                    stamp: Stamp::new(m.parse().ok()?, s.parse().ok()?),
                },
            ))
        })
        .collect())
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
            // The app's own index and cache, git's data and half-written copies stay out of the shared folder.
            if matches!(name.as_str(), ".delu/library" | ".git") || name.ends_with(".delu-part") {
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

/// Today's date (UTC) as `YYYY-MM-DD`, for conflict copy names.
fn today() -> String {
    let days = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() / 86_400) as i64;
    // Civil date from days since 1970 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Brings the mirror and the shared folder together. Safe to run again: a settled folder does nothing.
pub(crate) fn rescan(tree: &str, mirror: &Path, manifest_file: &Path) -> Result<Report> {
    let remote = list(tree)?;
    std::fs::create_dir_all(mirror).context("create mirror")?;
    let local = scan_local(mirror);
    let mut manifest = std::fs::read_to_string(manifest_file)
        .map(|t| Manifest::parse(&t))
        .unwrap_or_default();
    let remote_stamps: BTreeMap<String, Stamp> =
        remote.iter().map(|(k, v)| (k.clone(), v.stamp)).collect();
    let actions = plan(&remote_stamps, &local, &manifest);
    let mut rep = Report::default();
    let record = |manifest: &mut Manifest, rel: &str| {
        let l = std::fs::metadata(mirror.join(rel)).map(|m| stamp(&m));
        if let (Some(r), Ok(l)) = (remote_stamps.get(rel), l) {
            manifest.set(rel, *r, l);
        }
    };
    for action in actions {
        match action {
            Action::Pull(rel) => {
                let dest = mirror.join(&rel);
                if bool_call(
                    "safPull",
                    tree,
                    &remote[&rel].doc_id,
                    Some(&dest.to_string_lossy()),
                ) {
                    rep.pulled += 1;
                    record(&mut manifest, &rel);
                } else {
                    rep.failed += 1;
                }
            }
            Action::Push(rel) => {
                let src = mirror.join(&rel);
                if bool_call("safPush", tree, &rel, Some(&src.to_string_lossy())) {
                    rep.pushed += 1;
                    // The provider stamps the document itself: read the shared side again.
                    if let Ok(now) = list(tree) {
                        if let (Some(r), Ok(m)) = (now.get(&rel), std::fs::metadata(&src)) {
                            manifest.set(rel.as_str(), r.stamp, stamp(&m));
                        }
                    }
                } else {
                    rep.failed += 1;
                }
            }
            Action::DeleteLocal(rel) => {
                if std::fs::remove_file(mirror.join(&rel)).is_ok() {
                    rep.removed += 1;
                    manifest.remove(&rel);
                } else {
                    rep.failed += 1;
                }
            }
            Action::DeleteRemote(rel) => {
                // The shared side is gone from `remote` only for DeleteLocal; here the id comes from the manifest-time listing.
                if let Some(r) = remote.get(&rel) {
                    if bool_call("safRemove", tree, &r.doc_id, None) {
                        rep.removed += 1;
                        manifest.remove(&rel);
                    } else {
                        rep.failed += 1;
                    }
                }
            }
            Action::Conflict(rel) => {
                let copy = delu_sync::conflict_copy_name(&rel, "shared folder", &today());
                if bool_call(
                    "safPull",
                    tree,
                    &remote[&rel].doc_id,
                    Some(&mirror.join(&copy).to_string_lossy()),
                ) {
                    rep.conflicts += 1;
                    // Both versions are now local; the shared note is left as it is until the user keeps one.
                    if let (Some(r), Ok(m)) = (
                        remote_stamps.get(&rel),
                        std::fs::metadata(mirror.join(&rel)),
                    ) {
                        manifest.set(rel.as_str(), *r, stamp(&m));
                    }
                } else {
                    rep.failed += 1;
                }
            }
            other => log::warn!("android: unknown shared action {other:?}"),
        }
    }
    if let Some(dir) = manifest_file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    std::fs::write(manifest_file, manifest.to_string()).context("write manifest")?;
    Ok(rep)
}
