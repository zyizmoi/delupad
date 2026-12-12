//! Running a sync: opens the library as a repository, commits and syncs. Blocking; the app
//! calls it on a background thread. Time and the device name come in as arguments.

use std::path::PathBuf;

use delu_git::{Credentials, Error, GitConfig, GitVault, SyncBackend, SyncContext, SyncReport};

use super::model::civil_date;

/// Everything one sync needs to know.
#[derive(Debug, Clone)]
pub(crate) struct Target {
    /// The library folder (it is the repository).
    pub(crate) root: PathBuf,
    /// This device's name.
    pub(crate) device: String,
    /// The remote address.
    pub(crate) remote: String,
}

/// Commits every change in the folder as one commit; `None` if nothing changed.
pub(crate) fn commit_only(t: &Target, now_secs: i64) -> Result<Option<String>, Error> {
    let vault = GitVault::open_or_init(&t.root, GitConfig::new(t.device.clone()))?;
    vault.commit_pending(now_secs)
}

/// Commits, pulls (merging with Delu's rules) and pushes.
pub(crate) fn sync_once(
    t: &Target,
    creds: &Credentials,
    now_secs: i64,
) -> Result<SyncReport, Error> {
    let vault = GitVault::open_or_init(&t.root, GitConfig::new(t.device.clone()))?;
    vault.set_remote(&t.remote)?;
    let date = civil_date(now_secs);
    // Resolve clash snapshot ids through the store (format 5/6 libraries keep
    // ids in meta files, not index.json). Only when this root already is a
    // library; snapshot failures never fail the sync (review H1/M1).
    let internal = t.root.join(delu_doc::store::INTERNAL);
    let has_store = internal.is_dir() || t.root.join("index.json").is_file();
    let store = has_store
        .then(|| delu_doc::store::Store::open_library(t.root.clone()))
        .transpose()
        .ok()
        .flatten();
    let on_clash = move |path: &str, our: &str, local: &[u8], their: &str, remote: &[u8]| {
        if let Some(store) = &store {
            snapshot_clash_pair(store, &internal, path, our, local, their, remote);
        }
    };
    vault.sync(
        creds,
        &SyncContext {
            now_secs,
            date: &date,
            on_clash: Some(&on_clash),
        },
    )
}

/// Snapshots both sides of one clash into the note's version history before
/// the write, at the library's own history limit, and records the pair in a
/// sidecar (`clash-pairs.jsonl` beside the snapshots) so History can offer
/// exactly this pair later. Clash snapshots are plain versions: no named-
/// version labels, so they neither trim the user's named versions nor enjoy
/// the named-version budget exemption (review M1/M5).
/// Best-effort: failures are logged and never fail the sync — the clash pair
/// itself is already in the note.
#[allow(clippy::print_stderr)]
fn snapshot_clash_pair(
    store: &delu_doc::store::Store,
    internal: &std::path::Path,
    path: &str,
    our: &str,
    local: &[u8],
    their: &str,
    remote: &[u8],
) {
    let Some(id) = store.ids_at(path).into_iter().next() else {
        eprintln!("[delu-sync] clash snapshot skipped (no note id yet): {path}");
        return;
    };
    let limit = store.settings().history_limit();
    let now = delu_doc::time::now_ms();
    let mut written: Vec<(String, String)> = Vec::new();
    for (bytes, device) in [(local, our), (remote, their)] {
        let before: std::collections::HashSet<String> =
            delu_doc::versions::list(internal, &id, false)
                .iter()
                .map(|v| v.name.clone())
                .collect();
        match delu_doc::versions::snapshot_bytes(internal, &id, "md", bytes, now, limit, true) {
            Ok(_) => {}
            Err(e) => {
                eprintln!("[delu-sync] clash snapshot failed for {path}: {e}");
                continue;
            }
        }
        let after = delu_doc::versions::list(internal, &id, false);
        let name = after
            .iter()
            .find(|v| !before.contains(&v.name))
            .or_else(|| after.first())
            .map(|v| v.name.clone());
        if let Some(name) = name {
            written.push((device.to_string(), name));
        }
    }
    if written.len() == 2 {
        let line = serde_json::json!({
            "ts": now,
            "local_device": written[0].0,
            "local": written[0].1,
            "other_device": written[1].0,
            "other": written[1].1,
        })
        .to_string();
        let sidecar = internal.join("history").join(&id).join("clash-pairs.jsonl");
        match std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&sidecar)
        {
            Ok(mut f) => {
                use std::io::Write as _;
                if let Err(e) = writeln!(f, "{line}") {
                    eprintln!("[delu-sync] clash pair record failed for {path}: {e}");
                }
            }
            Err(e) => eprintln!("[delu-sync] clash pair record failed for {path}: {e}"),
        }
    } else {
        eprintln!(
            "[delu-sync] clash snapshot incomplete for {path}: {} of 2 sides written",
            written.len()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(root: &std::path::Path, device: &str, remote: &std::path::Path) -> Target {
        Target {
            root: root.to_path_buf(),
            device: device.into(),
            remote: remote.to_string_lossy().into_owned(),
        }
    }

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("delu-sync-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn two_devices_sync_through_a_bare_repo_and_a_clash_is_recorded() {
        let remote = temp("remote");
        git2::Repository::init_bare(&remote).unwrap();
        let (a, b) = (temp("a"), temp("b"));
        std::fs::write(a.join("Plan.md"), "# Plan\n\nOne.\n").unwrap();
        let ta = target(&a, "laptop", &remote);
        let tb = target(&b, "phone", &remote);
        let none = Credentials::none();
        let now = 1_796_342_400;

        let r = sync_once(&ta, &none, now).unwrap();
        assert!(r.pushed && !r.needs_attention());
        sync_once(&tb, &none, now + 1).unwrap();
        assert_eq!(
            std::fs::read_to_string(b.join("Plan.md")).unwrap(),
            "# Plan\n\nOne.\n"
        );
        // Establish the library on B so clash snapshots resolve a note id (H1).
        let mut store_b = delu_doc::store::Store::open_library(b.clone()).unwrap();
        let _ = store_b.list();
        let plan_id = store_b.ids_at("Plan.md").into_iter().next().unwrap();
        drop(store_b);

        // Both edit the same words.
        std::fs::write(a.join("Plan.md"), "# Plan\n\nLaptop.\n").unwrap();
        std::fs::write(b.join("Plan.md"), "# Plan\n\nPhone.\n").unwrap();
        sync_once(&ta, &none, now + 2).unwrap();
        let r = sync_once(&tb, &none, now + 3).unwrap();
        // No-conflicts behaviour: the clash mark lands in the note at its path,
        // the report records the clash path, and no conflict copy is made.
        assert!(r.conflicts.is_empty(), "{r:?}");
        assert!(!r.needs_attention(), "{r:?}");
        assert_eq!(r.clashes, ["Plan.md".to_string()], "{r:?}");
        let text = std::fs::read_to_string(b.join("Plan.md")).unwrap();
        assert!(
            text.contains("<!-- delu-clash -->")
                && text.contains("Laptop.")
                && text.contains("Phone."),
            "{text}"
        );
        assert!(!b.join("Plan (conflict 2026-12-04 laptop).md").exists());
        // Both sides were snapshot before the write (B's pre-sync text is
        // among them), unlabelled, with a sidecar pair recorded.
        let internal = b.join(delu_doc::store::INTERNAL);
        let snaps = delu_doc::versions::list(&internal, &plan_id, false);
        let texts: Vec<Vec<u8>> = snaps
            .iter()
            .map(|v| delu_doc::versions::read_bytes(&internal, &plan_id, &v.name, false).unwrap())
            .collect();
        assert!(
            texts.contains(&b"# Plan\n\nPhone.\n".to_vec()),
            "local pre-write snapshot: {snaps:?}"
        );
        assert!(
            texts.contains(&b"# Plan\n\nLaptop.\n".to_vec()),
            "other side snapshot: {snaps:?}"
        );
        assert!(
            snaps.iter().all(|v| v.label.is_none()),
            "no named-version labels: {snaps:?}"
        );
        let sidecar = std::fs::read_to_string(
            internal
                .join("history")
                .join(&plan_id)
                .join("clash-pairs.jsonl"),
        )
        .unwrap();
        assert!(sidecar.contains("\"other_device\":\"laptop\""), "{sidecar}");
        sync_once(&ta, &none, now + 4).unwrap();
        assert_eq!(std::fs::read_to_string(a.join("Plan.md")).unwrap(), text);
        for d in [remote, a, b] {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn clash_snapshot_failure_never_loses_a_side_or_the_sync() {
        let remote = temp("remote2");
        git2::Repository::init_bare(&remote).unwrap();
        let (a, b) = (temp("a2"), temp("b2"));
        std::fs::write(a.join("Plan.md"), "# Plan\n\nOne.\n").unwrap();
        let ta = target(&a, "laptop", &remote);
        let tb = target(&b, "phone", &remote);
        let none = Credentials::none();
        let now = 1_796_342_400;
        sync_once(&ta, &none, now).unwrap();
        sync_once(&tb, &none, now + 1).unwrap();
        let mut store_b = delu_doc::store::Store::open_library(b.clone()).unwrap();
        let _ = store_b.list();
        let plan_id = store_b.ids_at("Plan.md").into_iter().next().unwrap();
        drop(store_b);
        // Sabotage B's history dir for this note: a file where the dir belongs.
        let hist = b
            .join(delu_doc::store::INTERNAL)
            .join("history")
            .join(&plan_id);
        std::fs::create_dir_all(hist.parent().unwrap()).unwrap();
        if hist.is_dir() {
            std::fs::remove_dir_all(&hist).unwrap();
        }
        std::fs::write(&hist, b"not a dir").unwrap();
        std::fs::write(a.join("Plan.md"), "# Plan\n\nLaptop.\n").unwrap();
        std::fs::write(b.join("Plan.md"), "# Plan\n\nPhone.\n").unwrap();
        sync_once(&ta, &none, now + 2).unwrap();
        let r = sync_once(&tb, &none, now + 3).unwrap();
        assert_eq!(r.clashes, ["Plan.md".to_string()], "{r:?}");
        let text = std::fs::read_to_string(b.join("Plan.md")).unwrap();
        assert!(
            text.contains("Laptop.") && text.contains("Phone."),
            "both sides in note: {text}"
        );
        for d in [remote, a, b] {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn committing_twice_makes_one_commit() {
        let remote = temp("r2");
        let a = temp("a2");
        std::fs::write(a.join("n.md"), "x").unwrap();
        let t = target(&a, "laptop", &remote);
        assert!(commit_only(&t, 10).unwrap().is_some());
        assert!(commit_only(&t, 20).unwrap().is_none());
        let _ = (std::fs::remove_dir_all(a), std::fs::remove_dir_all(remote));
    }

    #[test]
    fn a_missing_remote_is_a_plain_error() {
        let a = temp("a3");
        std::fs::write(a.join("n.md"), "x").unwrap();
        let t = Target {
            root: a.clone(),
            device: "d".into(),
            remote: " ".into(),
        };
        let e = sync_once(&t, &Credentials::none(), 1).unwrap_err();
        assert_eq!(e.user_message(), "Sync is not set up yet.");
        let _ = std::fs::remove_dir_all(a);
    }
}
