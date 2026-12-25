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
#[allow(clippy::print_stderr)]
pub(crate) fn sync_once(
    t: &Target,
    creds: &Credentials,
    now_secs: i64,
) -> Result<SyncReport, Error> {
    // libgit2 is a transport of its own: it takes the same test rule as the others.
    #[cfg(test)]
    if !crate::delu_egress::test_may_reach_remote(&t.remote) {
        return Err(Error::BadRemote(
            "no network in tests: loopback only".into(),
        ));
    }
    let vault = GitVault::open_or_init(&t.root, GitConfig::new(t.device.clone()))?;
    vault.set_remote(&t.remote)?;
    let date = civil_date(now_secs);
    // One library store for the whole round (L1): clash snapshots and
    // pre-sync snapshots resolve note ids through the same
    // `AppHistory` instead of opening the library twice.
    let history = super::dsync::AppHistory::open(&t.root, t.device.clone());
    let clash_history = history.clone();
    let on_clash = move |path: &str, our: &str, local: &[u8], their: &str, remote: &[u8]| {
        clash_history.snapshot_clash_pair(path, our, local, their, remote);
    };
    // Before the checkout overwrites or deletes any file, its current
    // bytes go to History as a protected pre-sync snapshot (and a hint
    // is recorded); a refusal stops the sync before anything is
    // applied (branch unmoved). Whether a vanished path was a rename
    // or a true delete is decided after the pull, by id, in the
    // shared pass below — never here.
    let hook_history = history.clone();
    // The same texts, before and after, say which version of a clash is this
    // device's. Git has no device list: the other one is not named, and nothing
    // is read as deleted here.
    let on_presync = move |path: &str, bytes: &[u8], incoming: &[u8]| {
        let outcome = hook_history.snapshot_presync_path(path, bytes);
        if let Ok(id) = &outcome {
            hook_history.record_hint(path, bytes, id.clone());
            hook_history.record_clash_versions(path, bytes, incoming, &Default::default());
        }
        outcome.map(|_| ())
    };
    let result = vault.sync(
        creds,
        &SyncContext {
            now_secs,
            date: &date,
            on_clash: Some(&on_clash),
            on_presync: Some(&on_presync),
        },
    );
    // Post-round pass (sync-removed-notes §2.3, R3-B1): only when the
    // pull landed. A refused/failed pull applied nothing — no
    // checkout deleted anything — so the pass must not run at all
    // (notes missing from disk for other reasons are never trashed).
    // Its failures are logged, never turned into a sync error.
    if result.is_ok() {
        let now_ms = u64::try_from(now_secs).unwrap_or(0).saturating_mul(1000);
        match history.finish_sync_removed(now_ms) {
            Ok(report) => {
                for (id, why) in &report.failed {
                    crate::logging::write(&format!(
                        "[delu-sync] sync-removed pass failed for {id}: {why}"
                    ));
                }
            }
            Err(e) => {
                crate::logging::write(&format!("[delu-sync] sync-removed pass failed: {e}"));
            }
        }
        history.fit_budget();
    }
    result
}

/// The sentence Settings shows for a failed git sync. A refused pre-sync
/// snapshot names its file and says what to do (B1): free disk space or
/// fix that file's History folder, then sync again — nothing changed.
pub(crate) fn git_error_message(e: &Error) -> String {
    match e {
        Error::History { path, .. } => {
            format!(
                "Sync stopped before changing anything: couldn't save a backup copy of {path}. \
                 Free disk space or fix the History folder for it, then sync again. \
                 Your notes here are unchanged."
            )
        }
        other => other.user_message().to_owned(),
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
        delu_doc::test_dir::test_dir(&format!("delu-sync-{name}"))
    }

    #[test]
    fn a_test_cannot_sync_with_a_real_host() {
        let root = temp("away");
        let t = Target {
            root: root.clone(),
            device: "laptop".into(),
            remote: "https://git.probe.invalid/notes.git".into(),
        };
        let err = sync_once(&t, &Credentials::none(), 1_796_342_400).unwrap_err();
        assert!(
            matches!(&err, Error::BadRemote(m) if m.contains("loopback only")),
            "{err:?}"
        );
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
        // A is not a Delu library (B1): History is unavailable there
        // by design, so this pull proceeds without snapshots instead
        // of refusing (surfaced in the log).
        sync_once(&ta, &none, now + 4).unwrap();
        assert_eq!(std::fs::read_to_string(a.join("Plan.md")).unwrap(), text);
    }

    #[test]
    fn over_git_both_devices_know_their_own_words() {
        use std::path::Path;
        let remote = temp("remote-own");
        git2::Repository::init_bare(&remote).unwrap();
        let (a, b) = (temp("a-own"), temp("b-own"));
        std::fs::write(a.join("Plan.md"), "# Plan\n\nOne.\n").unwrap();
        let ta = target(&a, "laptop", &remote);
        let tb = target(&b, "phone", &remote);
        let none = Credentials::none();
        let now = 1_796_342_400;
        sync_once(&ta, &none, now).unwrap();
        sync_once(&tb, &none, now + 1).unwrap();
        let plan_id = |root: &Path| {
            let mut store = delu_doc::store::Store::open_library(root.to_path_buf()).unwrap();
            let _ = store.list();
            store.ids_at("Plan.md").into_iter().next().unwrap()
        };
        let (id_a, id_b) = (plan_id(&a), plan_id(&b));

        std::fs::write(a.join("Plan.md"), "# Plan\n\nLaptop.\n").unwrap();
        std::fs::write(b.join("Plan.md"), "# Plan\n\nPhone.\n").unwrap();
        sync_once(&ta, &none, now + 2).unwrap();
        sync_once(&tb, &none, now + 3).unwrap();
        sync_once(&ta, &none, now + 4).unwrap();

        let told = |root: &Path, id: &str| {
            let internal = root.join(delu_doc::store::INTERNAL);
            crate::history::clash_findings(&internal, id)
                .into_iter()
                .map(|f| (f.mine, f.theirs, f.device))
                .collect::<Vec<_>>()
        };
        let hash = |s: &str| delu_crypt::sha256_hex(s.as_bytes());
        // The pulling device and the merging one; git names no device.
        assert_eq!(
            told(&a, &id_a),
            [(hash("Laptop."), hash("Phone."), String::new())]
        );
        assert_eq!(
            told(&b, &id_b),
            [(hash("Phone."), hash("Laptop."), String::new())]
        );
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
        // B1 rule: B is a library and its History folder is broken, so
        // the pre-sync snapshot cannot be taken and the sync refuses
        // BEFORE anything is applied — no side is lost, and neither
        // file changes. (The old best-effort clash snapshot never
        // stopped the sync; the pre-sync snapshot now does.)
        let err = sync_once(&tb, &none, now + 3).unwrap_err();
        assert!(
            matches!(&err, Error::History { path, .. } if path == "Plan.md"),
            "{err:?}"
        );
        let message = git_error_message(&err);
        assert!(message.contains("Plan.md"), "{message}");
        assert!(message.contains("unchanged"), "{message}");
        assert_eq!(
            std::fs::read_to_string(b.join("Plan.md")).unwrap(),
            "# Plan\n\nPhone.\n",
            "B's side untouched: no clash mark, no overwrite"
        );
        assert_eq!(
            std::fs::read_to_string(a.join("Plan.md")).unwrap(),
            "# Plan\n\nLaptop.\n",
            "A's side untouched on the remote path"
        );
        // R3-B1: a refused pull applied nothing, so the post-round pass
        // must not run at all — the note stays live, nothing is trashed.
        {
            let mut store_b = delu_doc::store::Store::open_library(b.clone()).unwrap();
            assert!(
                store_b.list_trash().is_empty(),
                "refused pull trashes nothing"
            );
            assert!(store_b.list().iter().any(|e| e.id == plan_id), "still live");
            let internal = b.join(delu_doc::store::INTERNAL);
            assert!(delu_doc::versions::list(&internal, &plan_id, true).is_empty());
        }
    }

    /// B1 end to end: a pull that overwrites the on-device text on a
    /// library snapshots that text into History (pinned pre-sync)
    /// before the checkout applies.
    #[test]
    fn a_pull_snapshots_the_local_version_before_overwriting_it() {
        let remote = temp("remote3");
        git2::Repository::init_bare(&remote).unwrap();
        let (a, b) = (temp("a3"), temp("b3"));
        std::fs::write(a.join("Plan.md"), "# Plan\n\nOne.\n").unwrap();
        let ta = target(&a, "laptop", &remote);
        let tb = target(&b, "phone", &remote);
        let none = Credentials::none();
        let now = 1_796_342_400;
        sync_once(&ta, &none, now).unwrap();
        sync_once(&tb, &none, now + 1).unwrap();
        // B is a library from here on, so its pulls take snapshots.
        let mut store_b = delu_doc::store::Store::open_library(b.clone()).unwrap();
        let _ = store_b.list();
        let plan_id = store_b.ids_at("Plan.md").into_iter().next().unwrap();
        drop(store_b);
        // A moves the note on; B has not touched it since the last sync.
        std::fs::write(a.join("Plan.md"), "# Plan\n\nTwo.\n").unwrap();
        sync_once(&ta, &none, now + 2).unwrap();
        sync_once(&tb, &none, now + 3).unwrap();
        assert_eq!(
            std::fs::read_to_string(b.join("Plan.md")).unwrap(),
            "# Plan\n\nTwo.\n"
        );
        let internal = b.join(delu_doc::store::INTERNAL);
        let snaps = delu_doc::versions::list(&internal, &plan_id, false);
        let pinned: Vec<&delu_doc::versions::Version> = snaps
            .iter()
            .filter(|v| {
                std::fs::read_to_string(
                    internal
                        .join("history")
                        .join(&plan_id)
                        .join(format!("{}.pin", v.name)),
                )
                .is_ok_and(|s| s.trim() == "presync")
            })
            .collect();
        assert_eq!(pinned.len(), 1, "one pinned pre-sync snapshot: {snaps:?}");
        assert_eq!(
            delu_doc::versions::read_bytes(&internal, &plan_id, &pinned[0].name, false).unwrap(),
            b"# Plan\n\nOne.\n".to_vec(),
            "the snapshot holds the on-device text the pull overwrote"
        );
    }

    /// H1 end to end: a pull that deletes a note leaves it in the
    /// Trash (from its pre-sync snapshot), restorable from there.
    #[test]
    fn a_note_deleted_by_a_pull_lands_in_the_trash() {
        let remote = temp("remote4");
        git2::Repository::init_bare(&remote).unwrap();
        let (a, b) = (temp("a4"), temp("b4"));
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
        // A deletes the note; the deletion syncs to B.
        std::fs::remove_file(a.join("Plan.md")).unwrap();
        sync_once(&ta, &none, now + 2).unwrap();
        sync_once(&tb, &none, now + 3).unwrap();
        assert!(!b.join("Plan.md").exists(), "the pull deleted the file");
        let mut store_b = delu_doc::store::Store::open_library(b.clone()).unwrap();
        let trash = store_b.list_trash();
        assert!(
            trash.iter().any(|t| t.id == plan_id),
            "the sync-deleted note is reachable in the Trash: {trash:?}"
        );
        store_b.restore(&plan_id).unwrap();
        assert_eq!(
            std::fs::read_to_string(b.join("Plan.md")).unwrap(),
            "# Plan\n\nOne.\n",
            "restoring from the Trash brings the note back byte-exact"
        );
    }

    /// R2-B1 end to end: a rename, then a move, on the other device
    /// must not trash the note or its History on this device — the
    /// note stays live at its new path with its History attached.
    #[test]
    fn a_rename_and_a_move_on_the_other_device_keep_history_and_skip_the_trash() {
        let remote = temp("remote5");
        git2::Repository::init_bare(&remote).unwrap();
        let (a, b) = (temp("a5"), temp("b5"));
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
        let internal = b.join(delu_doc::store::INTERNAL);
        // A renames the note (same bytes); the rename syncs to B.
        std::fs::rename(a.join("Plan.md"), a.join("Renamed.md")).unwrap();
        sync_once(&ta, &none, now + 2).unwrap();
        sync_once(&tb, &none, now + 3).unwrap();
        assert!(!b.join("Plan.md").exists());
        assert_eq!(
            std::fs::read_to_string(b.join("Renamed.md")).unwrap(),
            "# Plan\n\nOne.\n"
        );
        {
            let mut store_b = delu_doc::store::Store::open_library(b.clone()).unwrap();
            assert!(
                store_b.list_trash().is_empty(),
                "a rename is not a delete: {:?}",
                store_b.list_trash()
            );
            assert!(
                delu_doc::versions::list(&internal, &plan_id, true).is_empty(),
                "History did not land in history-trash"
            );
            let _ = store_b.list();
            let live_id = store_b
                .ids_at("Renamed.md")
                .into_iter()
                .next()
                .expect("the renamed note is live");
            assert!(
                !delu_doc::versions::list(&internal, &live_id, false).is_empty(),
                "History followed the rename (id {live_id})"
            );
        }
        // A moves it into a folder; the move syncs to B the same way.
        std::fs::create_dir_all(a.join("Sub")).unwrap();
        std::fs::rename(a.join("Renamed.md"), a.join("Sub/Renamed.md")).unwrap();
        sync_once(&ta, &none, now + 4).unwrap();
        sync_once(&tb, &none, now + 5).unwrap();
        assert!(!b.join("Renamed.md").exists());
        assert_eq!(
            std::fs::read_to_string(b.join("Sub/Renamed.md")).unwrap(),
            "# Plan\n\nOne.\n"
        );
        let mut store_b = delu_doc::store::Store::open_library(b.clone()).unwrap();
        assert!(
            store_b.list_trash().is_empty(),
            "a move is not a delete: {:?}",
            store_b.list_trash()
        );
        assert!(delu_doc::versions::list(&internal, &plan_id, true).is_empty());
        let _ = store_b.list();
        let live_id = store_b
            .ids_at("Sub/Renamed.md")
            .into_iter()
            .next()
            .expect("the moved note is live");
        assert!(
            !delu_doc::versions::list(&internal, &live_id, false).is_empty(),
            "History followed the move (id {live_id})"
        );
    }

    /// Spec §4 #2, fast-forward path: B has not touched anything since
    /// the last sync, so A's rename arrives as a fast-forward checkout
    /// (the merge path is covered by the rename/move test above).
    #[test]
    fn a_rename_arriving_as_a_fast_forward_keeps_history_and_skips_the_trash() {
        let remote = temp("remote6");
        git2::Repository::init_bare(&remote).unwrap();
        let (a, b) = (temp("a6"), temp("b6"));
        std::fs::write(a.join("Plan.md"), "# Plan\n\nOne.\n").unwrap();
        let ta = target(&a, "laptop", &remote);
        let tb = target(&b, "phone", &remote);
        let none = Credentials::none();
        let now = 1_796_342_400;
        sync_once(&ta, &none, now).unwrap();
        sync_once(&tb, &none, now + 1).unwrap();
        // B becomes a library and pushes its library files, so A and B
        // share one head with no divergence from here on.
        let mut store_b = delu_doc::store::Store::open_library(b.clone()).unwrap();
        let _ = store_b.list();
        let plan_id = store_b.ids_at("Plan.md").into_iter().next().unwrap();
        drop(store_b);
        sync_once(&tb, &none, now + 2).unwrap();
        sync_once(&ta, &none, now + 3).unwrap();
        // A renames; B has touched nothing since, so B fast-forwards.
        std::fs::rename(a.join("Plan.md"), a.join("Renamed.md")).unwrap();
        sync_once(&ta, &none, now + 4).unwrap();
        let r = sync_once(&tb, &none, now + 5).unwrap();
        assert_eq!(format!("{:?}", r.pulled), "Updated", "fast-forward: {r:?}");
        assert!(!b.join("Plan.md").exists());
        assert_eq!(
            std::fs::read_to_string(b.join("Renamed.md")).unwrap(),
            "# Plan\n\nOne.\n"
        );
        let internal = b.join(delu_doc::store::INTERNAL);
        let mut store_b = delu_doc::store::Store::open_library(b.clone()).unwrap();
        assert!(store_b.list_trash().is_empty(), "a rename is not a delete");
        assert!(delu_doc::versions::list(&internal, &plan_id, true).is_empty());
        let _ = store_b.list();
        let live_id = store_b
            .ids_at("Renamed.md")
            .into_iter()
            .next()
            .expect("the renamed note is live");
        assert!(
            !delu_doc::versions::list(&internal, &live_id, false).is_empty(),
            "History followed the fast-forward rename (id {live_id})"
        );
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
    }
}
