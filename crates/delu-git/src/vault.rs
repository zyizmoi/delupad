//! [`GitVault`]: a vault folder that is also a git repository.

use std::path::Path;

use delu_sync::{detect_conflict_copy, gitattributes, is_synced};
use git2::build::CheckoutBuilder;
use git2::{
    Commit, ErrorCode, FetchOptions, Index, IndexAddOption, PushOptions, RemoteCallbacks,
    Repository, RepositoryInitOptions, Signature, Time,
};

use crate::credentials::Credentials;
use crate::merge::{Names, merge_trees};
use crate::report::{Pulled, SyncReport};
use crate::{Error, SyncBackend, SyncContext};

/// How many times a sync starts over when the remote moves under its feet.
const PUSH_ATTEMPTS: usize = 3;

/// A lock file older than this was left by a git program that stopped (a crash, a power cut).
const STALE_LOCK: std::time::Duration = std::time::Duration::from_mins(10);

/// Settings for one device's copy of the vault.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitConfig {
    /// Names this device. It becomes the author of commits, and names the conflict copies the
    /// *other* devices see ("Note (conflict 2026-12-04 laptop).md").
    pub device: String,
    /// The branch to sync. Used when the folder is not a repository yet.
    pub branch: String,
    /// The remote's name.
    pub remote: String,
}

impl GitConfig {
    /// Settings for `device` with branch `main` and remote `origin`.
    pub fn new(device: impl Into<String>) -> Self {
        Self {
            device: device.into(),
            branch: "main".into(),
            remote: "origin".into(),
        }
    }
}

/// A vault folder under version control, with the built-in sync on top.
///
/// The person never sees any of this: commits happen on a timer (see
/// [`CommitDebounce`](crate::CommitDebounce)) and on quit, and [`sync`](SyncBackend::sync)
/// pulls, merges with Delu's rules and pushes.
///
/// ```
/// use delu_git::{GitConfig, GitVault, SyncBackend};
///
/// let dir = tempfile::tempdir()?;
/// std::fs::write(dir.path().join("Plan.md"), "# Plan\n")?;
/// let vault = GitVault::open_or_init(dir.path(), GitConfig::new("laptop"))?;
/// assert!(vault.commit_pending(1_796_000_000)?.is_some());
/// assert!(vault.commit_pending(1_796_000_060)?.is_none()); // nothing changed since
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct GitVault {
    repo: Repository,
    config: GitConfig,
}

impl std::fmt::Debug for GitVault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitVault")
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}

/// Whether git holds the file at `path`: the one rule Delu Sync keeps too ([`is_synced`]).
fn is_shared(path: &Path) -> bool {
    is_synced(&path.to_string_lossy())
}

/// Takes out of `index` every file that is this device's own, among them what an earlier version
/// committed. Nothing on disk is touched.
fn drop_local(index: &mut Index) -> Result<(), git2::Error> {
    index.remove_all(
        ["*"],
        // 0 removes the entry, 1 leaves it.
        Some(&mut |path: &Path, _spec: &[u8]| i32::from(is_shared(path))),
    )
}

/// Blob ids by slash path for one tree (empty for no tree). Paths that
/// are not valid UTF-8 are skipped: they cannot be vault paths.
fn tree_oids(
    tree: Option<&git2::Tree<'_>>,
) -> Result<std::collections::BTreeMap<String, git2::Oid>, Error> {
    let mut out = std::collections::BTreeMap::new();
    let Some(tree) = tree else { return Ok(out) };
    tree.walk(git2::TreeWalkMode::PreOrder, |root, entry| {
        if entry.kind() == Some(git2::ObjectType::Blob)
            && let Ok(name) = entry.name()
        {
            out.insert(format!("{root}{name}"), entry.id());
        }
        git2::TreeWalkResult::Ok
    })?;
    Ok(out)
}

/// Adds one merge's results to the report. A retried sync (the push was refused) adds to what an
/// earlier attempt merged: its conflict copies are in the tree too, and the banner must still
/// name them.
fn absorb(
    report: &mut SyncReport,
    paths: Vec<String>,
    conflicts: Vec<crate::report::ConflictNotice>,
) {
    for p in paths {
        if !report.merged.contains(&p) {
            report.merged.push(p);
        }
    }
    for c in conflicts {
        if !report.conflicts.contains(&c) {
            report.conflicts.push(c);
        }
    }
}

fn head_commit(repo: &Repository) -> Result<Option<Commit<'_>>, Error> {
    match repo.head() {
        Ok(head) => Ok(Some(head.peel_to_commit()?)),
        Err(e) if matches!(e.code(), ErrorCode::UnbornBranch | ErrorCode::NotFound) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

impl GitVault {
    /// Opens the repository in `root`, or turns the folder into one. Also makes sure
    /// `.gitattributes` holds Delu's rule (see [`delu_sync::gitattributes`]): annotation logs are
    /// unioned by git itself too, for anyone who runs git on the folder by hand.
    ///
    /// Only `root` itself is looked at, never a repository further up.
    ///
    /// # Errors
    /// [`Error::Git`] if the repository cannot be opened or created, and [`Error::Busy`] if the
    /// attributes file cannot be written.
    pub fn open_or_init(root: &Path, config: GitConfig) -> Result<Self, Error> {
        let repo = match Repository::open(root) {
            Ok(r) => r,
            Err(e) if e.code() == ErrorCode::NotFound => {
                let mut opts = RepositoryInitOptions::new();
                opts.initial_head(&config.branch);
                Repository::init_opts(root, &opts)?
            }
            Err(e) => return Err(e.into()),
        };
        // Link entries from a remote are checked out as small plain files holding the target,
        // never as links: a shared or compromised remote cannot point a note outside the library.
        repo.config()?.set_bool("core.symlinks", false)?;
        let vault = Self { repo, config };
        vault.clear_stale_locks(STALE_LOCK);
        Self::ensure_attributes(root)?;
        Ok(vault)
    }

    /// Removes lock files that a crash or power cut left behind: the index lock, HEAD's, and the
    /// synced branch's local and tracking refs, when older than `max_age`. A fresh lock belongs to
    /// a git program still at work and is left alone.
    fn clear_stale_locks(&self, max_age: std::time::Duration) {
        let git = self.repo.path();
        let branch = self.current_branch();
        let candidates = [
            git.join("index.lock"),
            git.join("HEAD.lock"),
            git.join("refs/heads").join(format!("{branch}.lock")),
            git.join("refs/remotes")
                .join(&self.config.remote)
                .join(format!("{branch}.lock")),
        ];
        for lock in candidates {
            let stale = std::fs::metadata(&lock)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age >= max_age);
            if stale {
                let _ = std::fs::remove_file(&lock);
            }
        }
    }

    /// Refuses to commit or sync over an operation started by hand (a merge with conflict
    /// markers in the files, a rebase) or a detached HEAD, which would commit markers or sync the
    /// wrong branch.
    fn check_state(&self) -> Result<(), Error> {
        let state = self.repo.state();
        if state != git2::RepositoryState::Clean {
            return Err(Error::Unfinished(format!("{state:?}")));
        }
        if self.repo.head_detached().unwrap_or(false) {
            return Err(Error::Unfinished("detached HEAD".to_owned()));
        }
        Ok(())
    }

    fn ensure_attributes(root: &Path) -> Result<(), Error> {
        let path = root.join(".gitattributes");
        let want = gitattributes();
        let rule = want
            .lines()
            .find(|l| !l.starts_with('#'))
            .unwrap_or_default();
        // Only a missing file reads as empty: one that cannot be read (or is not UTF-8) is the
        // user's and is never replaced by Delu's line alone.
        let current = match std::fs::read(&path) {
            Ok(bytes) => String::from_utf8(bytes).map_err(|_| Error::Busy)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(_) => return Err(Error::Busy),
        };
        if current.lines().any(|l| l.trim() == rule) {
            return Ok(());
        }
        let mut next = current;
        if !next.is_empty() && !next.ends_with('\n') {
            next.push('\n');
        }
        next.push_str(want);
        // Written beside it and renamed over it, so a crash never leaves half a file.
        let tmp = root.join(".delu-tmp-gitattributes");
        std::fs::write(&tmp, next).map_err(|_| Error::Busy)?;
        std::fs::rename(&tmp, &path).map_err(|_| {
            let _ = std::fs::remove_file(&tmp);
            Error::Busy
        })
    }

    /// The settings this vault was opened with.
    pub fn config(&self) -> &GitConfig {
        &self.config
    }

    /// Points the remote at `url` (an HTTPS or SSH address, or a local path), creating it if
    /// needed. A remote that is already set to another address is replaced: the app asks first
    /// ([`GitVault::remote_differs`]).
    ///
    /// `http://` and `git://` addresses are refused (they would send the notes, and a token, in
    /// the clear), and so is an address with a password in it (it would be stored in
    /// `.git/config`; the token belongs in the secret store, under [`crate::token_secret_key`]).
    ///
    /// # Errors
    /// [`Error::BadRemote`] for an empty, unencrypted or password-carrying address, or
    /// [`Error::Git`].
    pub fn set_remote(&self, url: &str) -> Result<(), Error> {
        let url = url.trim();
        crate::credentials::classify_remote(url)?;
        match self.repo.find_remote(&self.config.remote) {
            Ok(r) if r.url().is_ok_and(|u| u == url) => Ok(()),
            Ok(_) => Ok(self.repo.remote_set_url(&self.config.remote, url)?),
            Err(_) => {
                self.repo.remote(&self.config.remote, url)?;
                Ok(())
            }
        }
    }

    /// True when a remote is already set to an address other than `url`: replacing it would
    /// point an existing library at another place, so the app asks the person first.
    pub fn remote_differs(&self, url: &str) -> bool {
        self.remote_url().is_some_and(|u| u != url.trim())
    }

    /// The remote's address, if one is set.
    pub fn remote_url(&self) -> Option<String> {
        self.repo
            .find_remote(&self.config.remote)
            .ok()
            .and_then(|r| r.url().map(str::to_owned).ok())
    }

    fn signature(&self, now_secs: i64) -> Result<Signature<'static>, Error> {
        let device = if self.config.device.trim().is_empty() {
            "device"
        } else {
            self.config.device.trim()
        };
        Ok(Signature::new(
            device,
            "delu-pad@localhost",
            &Time::new(now_secs, 0),
        )?)
    }

    fn branch_ref(&self) -> String {
        format!("refs/heads/{}", self.current_branch())
    }

    fn current_branch(&self) -> String {
        self.repo
            .head()
            .ok()
            .and_then(|h| h.shorthand().map(str::to_owned).ok())
            .or_else(|| {
                // Unborn: HEAD names a branch that has no commits yet.
                let head = self.repo.find_reference("HEAD").ok()?;
                let target = head.symbolic_target().ok()??;
                target.strip_prefix("refs/heads/").map(str::to_owned)
            })
            .unwrap_or_else(|| self.config.branch.clone())
    }

    fn tracking_ref(&self) -> String {
        format!(
            "refs/remotes/{}/{}",
            self.config.remote,
            self.current_branch()
        )
    }

    fn callbacks<'a>(plan: &'a mut crate::credentials::Plan<'_>) -> RemoteCallbacks<'a> {
        let mut cb = RemoteCallbacks::new();
        cb.credentials(move |url, user, allowed| plan.next(url, user, allowed));
        cb
    }

    fn fetch(&self, creds: &Credentials) -> Result<(), Error> {
        let mut remote = self
            .repo
            .find_remote(&self.config.remote)
            .map_err(|_| Error::NoRemote)?;
        let mut plan = creds.plan();
        let mut opts = FetchOptions::new();
        opts.remote_callbacks(Self::callbacks(&mut plan));
        let branch = self.current_branch();
        let spec = format!(
            "+refs/heads/{branch}:refs/remotes/{}/{branch}",
            self.config.remote
        );
        remote.fetch(&[spec], Some(&mut opts), None)?;
        Ok(())
    }

    /// Brings the remote's commits in: nothing, a fast-forward, or a merge with Delu's rules.
    fn integrate(&self, ctx: &SyncContext<'_>, report: &mut SyncReport) -> Result<(), Error> {
        let theirs = match self.repo.find_reference(&self.tracking_ref()) {
            Ok(r) => r.peel_to_commit()?,
            Err(_) => return Ok(()), // An empty remote.
        };
        // What the remote holds of another device's own files is never written here.
        let incoming = self.shared_tree(&theirs.tree()?)?;
        let Some(ours) = head_commit(&self.repo)? else {
            return self.fast_forward(&theirs, &incoming, ctx, report);
        };
        if ours.id() == theirs.id() || self.repo.graph_descendant_of(ours.id(), theirs.id())? {
            return Ok(()); // We are ahead (or level): nothing to take.
        }
        if self.repo.graph_descendant_of(theirs.id(), ours.id())? {
            return self.fast_forward(&theirs, &incoming, ctx, report);
        }

        let base = self
            .repo
            .merge_base(ours.id(), theirs.id())
            .ok()
            .map(|id| self.repo.find_commit(id))
            .transpose()?
            .map(|c| c.tree())
            .transpose()?;
        let their_device = theirs.author().name().map_or_default(str::to_owned);
        let their_device = if their_device.trim().is_empty() {
            "other device".to_owned()
        } else {
            their_device
        };
        let our_device = if self.config.device.trim().is_empty() {
            "device"
        } else {
            self.config.device.trim()
        };
        let names = Names {
            our_device,
            their_device: &their_device,
            date: ctx.date,
        };
        let merged = merge_trees(&self.repo, base.as_ref(), &ours.tree()?, &incoming, &names)?;
        if merged.tree == incoming.id() {
            // Everything we had is already in their version (a new device whose only change is
            // the attributes file, say): take theirs as it is, without a merge commit.
            return self.fast_forward(&theirs, &incoming, ctx, report);
        }
        report.clashes = merged.clashes.iter().map(|(p, _, _)| p.clone()).collect();
        if let Some(on_clash) = ctx.on_clash {
            for (path, local, remote) in &merged.clashes {
                on_clash(path, our_device, local, &their_device, remote);
            }
        }
        let tree = self.repo.find_tree(merged.tree)?;
        let sig = self.signature(ctx.now_secs)?;
        let message = format!("Merge changes from {their_device}");
        let id = self
            .repo
            .commit(None, &sig, &sig, &message, &tree, &[&ours, &theirs])?;
        self.checkout_and_move(&tree, id, "merge", ctx.on_presync)?;
        report.pulled = Pulled::Merged;
        absorb(report, merged.paths, merged.conflicts);
        Ok(())
    }

    /// `tree` without the files that are a device's own.
    fn shared_tree(&self, tree: &git2::Tree<'_>) -> Result<git2::Tree<'_>, Error> {
        let mut index = Index::new()?;
        index.read_tree(tree)?;
        drop_local(&mut index)?;
        Ok(self.repo.find_tree(index.write_tree_to(&self.repo)?)?)
    }

    /// Moves to `theirs`, writing `incoming` (its tree as [`Self::shared_tree`] leaves it). Where
    /// the two differ, the next commit takes the rest out of git.
    fn fast_forward(
        &self,
        theirs: &Commit<'_>,
        incoming: &git2::Tree<'_>,
        ctx: &SyncContext<'_>,
        report: &mut SyncReport,
    ) -> Result<(), Error> {
        self.checkout_and_move(incoming, theirs.id(), "fast-forward", ctx.on_presync)?;
        report.pulled = Pulled::Updated;
        Ok(())
    }

    /// Writes `tree` into the folder, then moves the branch to `commit`.
    ///
    /// The checkout is the safe kind: a file the person changed since the last commit is not
    /// overwritten (the call fails with [`Error::Busy`] and the branch does not move).
    /// Before it, `on_presync` snapshots the current bytes of every file
    /// the checkout will overwrite or delete (and any untracked file it
    /// would replace); a failed snapshot fails the sync with
    /// [`Error::History`] and the branch does not move either.
    fn checkout_and_move(
        &self,
        tree: &git2::Tree<'_>,
        commit: git2::Oid,
        why: &str,
        on_presync: Option<crate::PresyncHook<'_>>,
    ) -> Result<(), Error> {
        self.presync_affected(tree, on_presync)?;
        self.repo
            .checkout_tree(tree.as_object(), Some(CheckoutBuilder::new().safe()))?;
        let branch = self.branch_ref();
        self.repo
            .reference(&branch, commit, true, &format!("delu sync: {why}"))?;
        self.repo.set_head(&branch)?;
        Ok(())
    }

    /// Calls `on_presync` with this device's current bytes, and the bytes
    /// coming in (none for a deletion), for each file checking out
    /// `target` would overwrite or delete, in path order.
    /// Bytes come from the working file when it can be read (it is
    /// the version on the device), else from the HEAD blob. A file the
    /// target adds is snapshotted only when an untracked working file
    /// already sits at its path with different bytes. Paths are walked
    /// from the trees, so a path that is not valid UTF-8 never reaches
    /// the hook (it cannot be a vault path either).
    fn presync_affected(
        &self,
        target: &git2::Tree<'_>,
        on_presync: Option<crate::PresyncHook<'_>>,
    ) -> Result<(), Error> {
        let Some(hook) = on_presync else {
            return Ok(());
        };
        let head = head_commit(&self.repo)?;
        let head_tree = head.as_ref().map(git2::Commit::tree).transpose()?;
        let ours = tree_oids(head_tree.as_ref())?;
        let theirs = tree_oids(Some(target))?;
        let workdir = self.repo.workdir().map(std::path::Path::to_path_buf);
        let working = |path: &str| -> Option<Vec<u8>> {
            let dir = workdir.as_deref()?;
            std::fs::read(dir.join(path)).ok()
        };
        for (path, oid) in &ours {
            if theirs.get(path) == Some(oid) {
                continue;
            }
            let bytes = match working(path) {
                Some(b) => b,
                None => self.repo.find_blob(*oid)?.content().to_vec(),
            };
            let incoming = theirs
                .get(path)
                .map(|oid| self.repo.find_blob(*oid))
                .transpose()?;
            let incoming = incoming.as_ref().map_or(&[][..], |blob| blob.content());
            hook(path, &bytes, incoming).map_err(|detail| Error::History {
                path: path.clone(),
                detail,
            })?;
        }
        for (path, oid) in &theirs {
            if ours.contains_key(path) {
                continue;
            }
            let incoming = self.repo.find_blob(*oid)?;
            if let Some(bytes) = working(path)
                && bytes != incoming.content()
            {
                hook(path, &bytes, incoming.content()).map_err(|detail| Error::History {
                    path: path.clone(),
                    detail,
                })?;
            }
        }
        Ok(())
    }

    /// Sends the branch. Returns false if the remote already has it.
    fn push(&self, creds: &Credentials) -> Result<bool, Error> {
        let Some(ours) = head_commit(&self.repo)? else {
            return Ok(false);
        };
        let tracking = self.repo.find_reference(&self.tracking_ref()).ok();
        if tracking.and_then(|r| r.target()) == Some(ours.id()) {
            return Ok(false);
        }
        let mut remote = self
            .repo
            .find_remote(&self.config.remote)
            .map_err(|_| Error::NoRemote)?;
        let mut plan = creds.plan();
        let mut refused: Option<String> = None;
        {
            let mut cb = Self::callbacks(&mut plan);
            cb.push_update_reference(|_name, status| {
                if let Some(s) = status {
                    refused = Some(s.to_owned());
                }
                Ok(())
            });
            let mut opts = PushOptions::new();
            opts.remote_callbacks(cb);
            let branch = self.current_branch();
            remote.push(
                &[format!("refs/heads/{branch}:refs/heads/{branch}")],
                Some(&mut opts),
            )?;
        }
        if refused.is_some() {
            return Err(Error::Rejected);
        }
        self.repo
            .reference(&self.tracking_ref(), ours.id(), true, "delu sync: pushed")?;
        Ok(true)
    }
}

impl SyncBackend for GitVault {
    fn commit_pending(&self, now_secs: i64) -> Result<Option<String>, Error> {
        self.check_state()?;
        let mut index = self.repo.index()?;
        // The person's own `.gitignore` counts too: `add_all` reads it.
        index.add_all(
            ["*"],
            IndexAddOption::DEFAULT,
            Some(&mut |path: &Path, _spec: &[u8]| i32::from(!is_shared(path))),
        )?;
        index.update_all(["*"], None)?;
        drop_local(&mut index)?;
        index.write()?;
        let tree = self.repo.find_tree(index.write_tree()?)?;
        let parent = head_commit(&self.repo)?;
        match &parent {
            Some(p) if p.tree_id() == tree.id() => return Ok(None),
            None if tree.is_empty() => return Ok(None),
            _ => {}
        }
        let sig = self.signature(now_secs)?;
        let message = format!("Update from {}", sig.name().unwrap_or("device"));
        let parents: Vec<&Commit<'_>> = parent.iter().collect();
        let id = self
            .repo
            .commit(Some("HEAD"), &sig, &sig, &message, &tree, &parents)?;
        Ok(Some(id.to_string()))
    }

    fn sync(&self, creds: &Credentials, ctx: &SyncContext<'_>) -> Result<SyncReport, Error> {
        self.check_state()?;
        let mut report = SyncReport {
            committed: self.commit_pending(ctx.now_secs)?,
            ..SyncReport::default()
        };
        if self.remote_url().is_none() {
            return Err(Error::NoRemote);
        }
        for attempt in 1..=PUSH_ATTEMPTS {
            self.fetch(creds)?;
            self.integrate(ctx, &mut report)?;
            // A remote that still holds a device's own files loses them with this commit.
            self.commit_pending(ctx.now_secs)?;
            match self.push(creds) {
                Ok(pushed) => {
                    report.pushed |= pushed;
                    return Ok(report);
                }
                Err(Error::Rejected) if attempt < PUSH_ATTEMPTS => {}
                Err(e) => return Err(e),
            }
        }
        Err(Error::Rejected)
    }

    fn conflict_copies(&self) -> Result<Vec<String>, Error> {
        let Some(head) = head_commit(&self.repo)? else {
            return Ok(Vec::new());
        };
        let mut found = Vec::new();
        head.tree()?
            .walk(git2::TreeWalkMode::PreOrder, |root, entry| {
                if let Ok(name) = entry.name() {
                    let path = format!("{root}{name}");
                    if detect_conflict_copy(&path).is_some() {
                        found.push(path);
                    }
                }
                git2::TreeWalkResult::Ok
            })?;
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// The checkout that brings the remote's version in is the safe kind: an edit made since the
    /// last commit (the person typing while a sync runs) stops it, and the branch does not move.
    #[test]
    fn checkout_and_move_never_overwrites_an_uncommitted_edit() {
        let dir = tempfile::tempdir().unwrap();
        let plan = dir.path().join("Plan.md");
        std::fs::write(&plan, "v1\n").unwrap();
        let v = GitVault::open_or_init(dir.path(), GitConfig::new("laptop")).unwrap();
        v.commit_pending(1_796_000_000).unwrap();
        let head = head_commit(&v.repo).unwrap().unwrap();
        // The remote's version: v2, as a commit on top that the branch does not point at yet.
        let blob = v.repo.blob(b"v2\n").unwrap();
        let mut tb = v.repo.treebuilder(Some(&head.tree().unwrap())).unwrap();
        tb.insert("Plan.md", blob, 0o100_644).unwrap();
        let tree = v.repo.find_tree(tb.write().unwrap()).unwrap();
        let sig = v.signature(1_796_000_010).unwrap();
        let theirs = v
            .repo
            .commit(None, &sig, &sig, "theirs", &tree, &[&head])
            .unwrap();
        // The person types meanwhile.
        std::fs::write(&plan, "typed\n").unwrap();
        let err = v
            .checkout_and_move(&tree, theirs, "fast-forward", None)
            .unwrap_err();
        assert!(matches!(err, Error::Busy), "{err:?}");
        assert_eq!(std::fs::read_to_string(&plan).unwrap(), "typed\n");
        assert_eq!(head_commit(&v.repo).unwrap().unwrap().id(), head.id());
    }

    #[test]
    fn a_retried_merge_keeps_the_conflicts_an_earlier_attempt_found() {
        let mut report = SyncReport::default();
        let first = crate::report::ConflictNotice {
            path: "Plan.md".into(),
            kind: crate::ConflictKind::SameTextEdited,
            copy: Some("Plan (conflict).md".into()),
        };
        absorb(&mut report, vec!["Plan.md".into()], vec![first.clone()]);
        // The retry merges cleanly, touching the same note again.
        absorb(&mut report, vec!["Plan.md".into()], Vec::new());
        assert_eq!(report.conflicts, vec![first]);
        assert_eq!(report.merged, ["Plan.md"]);
    }

    #[test]
    fn presync_hook_runs_before_the_checkout_with_the_current_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let plan = dir.path().join("Plan.md");
        let gone = dir.path().join("Gone.md");
        std::fs::write(&plan, "ours\n").unwrap();
        std::fs::write(&gone, "to be deleted\n").unwrap();
        let v = GitVault::open_or_init(dir.path(), GitConfig::new("laptop")).unwrap();
        v.commit_pending(1_796_000_000).unwrap();
        let head = head_commit(&v.repo).unwrap().unwrap();
        // Their version: Plan changed, Gone deleted.
        let blob = v.repo.blob(b"theirs\n").unwrap();
        let mut tb = v.repo.treebuilder(Some(&head.tree().unwrap())).unwrap();
        tb.insert("Plan.md", blob, 0o100_644).unwrap();
        tb.remove("Gone.md").unwrap();
        let tree = v.repo.find_tree(tb.write().unwrap()).unwrap();
        let sig = v.signature(1_796_000_010).unwrap();
        let theirs = v
            .repo
            .commit(None, &sig, &sig, "theirs", &tree, &[&head])
            .unwrap();
        let seen = std::sync::Mutex::new(Vec::<(String, Vec<u8>, Vec<u8>)>::new());
        let hook = |path: &str, bytes: &[u8], incoming: &[u8]| -> Result<(), String> {
            seen.lock()
                .unwrap()
                .push((path.to_owned(), bytes.to_vec(), incoming.to_vec()));
            Ok(())
        };
        v.checkout_and_move(&tree, theirs, "fast-forward", Some(&hook))
            .unwrap();
        assert_eq!(
            *seen.lock().unwrap(),
            vec![
                (
                    "Gone.md".to_owned(),
                    b"to be deleted\n".to_vec(),
                    Vec::new()
                ),
                (
                    "Plan.md".to_owned(),
                    b"ours\n".to_vec(),
                    b"theirs\n".to_vec()
                ),
            ],
            "the deleted and the overwritten file are both snapshotted first, with what comes in"
        );
        assert_eq!(std::fs::read_to_string(&plan).unwrap(), "theirs\n");
        assert!(!gone.exists());
    }

    #[test]
    fn a_failed_presync_snapshot_blocks_the_apply_and_the_branch_stays() {
        let dir = tempfile::tempdir().unwrap();
        let plan = dir.path().join("Plan.md");
        std::fs::write(&plan, "ours\n").unwrap();
        let v = GitVault::open_or_init(dir.path(), GitConfig::new("laptop")).unwrap();
        v.commit_pending(1_796_000_000).unwrap();
        let head = head_commit(&v.repo).unwrap().unwrap();
        let blob = v.repo.blob(b"theirs\n").unwrap();
        let mut tb = v.repo.treebuilder(Some(&head.tree().unwrap())).unwrap();
        tb.insert("Plan.md", blob, 0o100_644).unwrap();
        let tree = v.repo.find_tree(tb.write().unwrap()).unwrap();
        let sig = v.signature(1_796_000_010).unwrap();
        let theirs = v
            .repo
            .commit(None, &sig, &sig, "theirs", &tree, &[&head])
            .unwrap();
        let hook =
            |_: &str, _: &[u8], _: &[u8]| -> Result<(), String> { Err("no room".to_owned()) };
        let err = v
            .checkout_and_move(&tree, theirs, "fast-forward", Some(&hook))
            .unwrap_err();
        assert!(
            matches!(&err, Error::History { path, detail } if path == "Plan.md" && detail == "no room"),
            "{err:?} (the hook's cause is kept, L2)"
        );
        assert!(
            err.to_string().contains("no room"),
            "the cause reaches the log through Display: {err}"
        );
        assert_eq!(std::fs::read_to_string(&plan).unwrap(), "ours\n");
        assert_eq!(head_commit(&v.repo).unwrap().unwrap().id(), head.id());
    }

    #[test]
    fn presync_snapshots_an_untracked_file_the_target_would_replace() {
        // N2: the untracked branch of `presync_affected` — the target
        // adds a path where an untracked working file with different
        // bytes already sits; identical bytes need no snapshot.
        for (working, expect_hook) in [
            (b"mine\n".as_slice(), true),
            (b"theirs\n".as_slice(), false),
        ] {
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("Plan.md"), "ours\n").unwrap();
            let v = GitVault::open_or_init(dir.path(), GitConfig::new("laptop")).unwrap();
            v.commit_pending(1_796_000_000).unwrap();
            let head = head_commit(&v.repo).unwrap().unwrap();
            std::fs::write(dir.path().join("New.md"), working).unwrap();
            let blob = v.repo.blob(b"theirs\n").unwrap();
            let mut tb = v.repo.treebuilder(Some(&head.tree().unwrap())).unwrap();
            tb.insert("New.md", blob, 0o100_644).unwrap();
            let tree = v.repo.find_tree(tb.write().unwrap()).unwrap();
            let sig = v.signature(1_796_000_010).unwrap();
            let theirs = v
                .repo
                .commit(None, &sig, &sig, "theirs", &tree, &[&head])
                .unwrap();
            let seen = std::sync::Mutex::new(Vec::<(String, Vec<u8>)>::new());
            let hook = |path: &str, bytes: &[u8], _: &[u8]| -> Result<(), String> {
                seen.lock().unwrap().push((path.to_owned(), bytes.to_vec()));
                Ok(())
            };
            let moved = v.checkout_and_move(&tree, theirs, "fast-forward", Some(&hook));
            let seen = seen.lock().unwrap();
            if expect_hook {
                // The safe checkout refuses to overwrite the untracked
                // file (Busy, branch unmoved) — but only after the
                // pre-sync hook was offered its bytes.
                assert!(
                    matches!(moved, Err(Error::Busy)),
                    "safe checkout refuses the untracked overwrite: {moved:?}"
                );
                assert_eq!(
                    *seen,
                    vec![("New.md".to_owned(), b"mine\n".to_vec())],
                    "the untracked bytes are snapshotted first"
                );
                assert_eq!(
                    std::fs::read_to_string(dir.path().join("New.md")).unwrap(),
                    "mine\n",
                    "the untracked file is untouched"
                );
            } else {
                // Even identical bytes: the safe checkout will not
                // touch an untracked path (Busy) — but no snapshot was
                // needed, so the hook stayed silent.
                assert!(
                    matches!(moved, Err(Error::Busy)),
                    "safe checkout refuses the untracked path: {moved:?}"
                );
                assert!(
                    seen.is_empty(),
                    "identical bytes need no snapshot: {seen:?}"
                );
                assert_eq!(
                    std::fs::read_to_string(dir.path().join("New.md")).unwrap(),
                    "theirs\n"
                );
            }
        }
    }
}
