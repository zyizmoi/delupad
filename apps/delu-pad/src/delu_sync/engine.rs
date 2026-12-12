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
    let root = t.root.clone();
    let on_clash = move |path: &str, our: &str, local: &[u8], their: &str, remote: &[u8]| {
        snapshot_clash_pair(&root, path, our, local, their, remote);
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

/// Snapshots both sides of one clash into the note's version history, labelled
/// with each device's name, so History can offer the pair for review (§7).
/// Best-effort: a failure here never fails the sync — the clash pair itself
/// is already in the note.
fn snapshot_clash_pair(
    root: &std::path::Path,
    path: &str,
    our: &str,
    local: &[u8],
    their: &str,
    remote: &[u8],
) {
    let Some(id) = clash_note_id(root, path) else {
        return;
    };
    let internal = root.join(delu_doc::store::INTERNAL);
    let now = delu_doc::time::now_ms();
    for (bytes, device) in [(local, our), (remote, their)] {
        let before: std::collections::HashSet<String> =
            delu_doc::versions::list(&internal, &id, false)
                .iter()
                .map(|v| v.name.clone())
                .collect();
        if delu_doc::versions::snapshot_bytes(
            &internal,
            &id,
            "md",
            bytes,
            now,
            delu_doc::versions::DEFAULT_LIMIT,
            true,
        )
        .is_err()
        {
            continue;
        }
        if let Some(newest) = delu_doc::versions::list(&internal, &id, false)
            .into_iter()
            .find(|v| !before.contains(&v.name))
        {
            let _ =
                delu_doc::versions::set_label(&internal, &id, &newest.name, Some(device), false);
        }
    }
}

/// The note id the library index holds for `rel`, from either layout's index file.
fn clash_note_id(root: &std::path::Path, rel: &str) -> Option<String> {
    for index in [
        root.join(delu_doc::store::INTERNAL).join("index.json"),
        root.join("index.json"),
    ] {
        let Ok(text) = std::fs::read_to_string(&index) else {
            continue;
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        if let Some(id) = value
            .get(rel)
            .and_then(|e| e.get("id"))
            .and_then(|i| i.as_str())
            .filter(|i| !i.is_empty())
        {
            return Some(id.to_string());
        }
    }
    None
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
        sync_once(&ta, &none, now + 4).unwrap();
        assert_eq!(std::fs::read_to_string(a.join("Plan.md")).unwrap(), text);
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
