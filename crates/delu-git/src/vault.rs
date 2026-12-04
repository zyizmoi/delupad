//! [`GitVault`]: a vault folder that is also a git repository.

use std::path::Path;

use delu_sync::{detect_conflict_copy, gitattributes};
use git2::build::CheckoutBuilder;
use git2::{
    Commit, ErrorCode, FetchOptions, IndexAddOption, PushOptions, RemoteCallbacks, Repository,
    RepositoryInitOptions, Signature, Time,
};

use crate::credentials::Credentials;
use crate::merge::{Names, merge_trees};
use crate::report::{Pulled, SyncReport};
use crate::{Error, SyncBackend, SyncContext};

/// How many times a sync starts over when the remote moves under its feet.
const PUSH_ATTEMPTS: usize = 3;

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

/// Files the sync never stores: half-written files left by an interrupted save.
fn is_temp(path: &Path) -> bool {
    path.components().any(|c| {
        c.as_os_str()
            .to_str()
            .is_some_and(|n| n.starts_with(".delu-tmp-"))
    })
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
        Self::ensure_attributes(root)?;
        Ok(Self { repo, config })
    }

    fn ensure_attributes(root: &Path) -> Result<(), Error> {
        let path = root.join(".gitattributes");
        let want = gitattributes();
        let rule = want
            .lines()
            .find(|l| !l.starts_with('#'))
            .unwrap_or_default();
        let current = std::fs::read_to_string(&path).unwrap_or_default();
        if current.lines().any(|l| l.trim() == rule) {
            return Ok(());
        }
        let mut next = current;
        if !next.is_empty() && !next.ends_with('\n') {
            next.push('\n');
        }
        next.push_str(want);
        std::fs::write(&path, next).map_err(|_| Error::Busy)
    }

    /// The settings this vault was opened with.
    pub fn config(&self) -> &GitConfig {
        &self.config
    }

    /// Points the remote at `url` (an HTTPS or SSH address, or a local path), creating it if
    /// needed.
    ///
    /// # Errors
    /// [`Error::BadRemote`] for an empty address, or [`Error::Git`].
    pub fn set_remote(&self, url: &str) -> Result<(), Error> {
        let url = url.trim();
        if url.is_empty() {
            return Err(Error::BadRemote(url.to_owned()));
        }
        match self.repo.find_remote(&self.config.remote) {
            Ok(r) if r.url().is_ok_and(|u| u == url) => Ok(()),
            Ok(_) => Ok(self.repo.remote_set_url(&self.config.remote, url)?),
            Err(_) => {
                self.repo.remote(&self.config.remote, url)?;
                Ok(())
            }
        }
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
        cb.credentials(move |_url, user, allowed| plan.next(user, allowed));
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
        let Some(ours) = head_commit(&self.repo)? else {
            return self.fast_forward(&theirs, report);
        };
        if ours.id() == theirs.id() || self.repo.graph_descendant_of(ours.id(), theirs.id())? {
            return Ok(()); // We are ahead (or level): nothing to take.
        }
        if self.repo.graph_descendant_of(theirs.id(), ours.id())? {
            return self.fast_forward(&theirs, report);
        }

        let base = self
            .repo
            .merge_base(ours.id(), theirs.id())
            .ok()
            .map(|id| self.repo.find_commit(id))
            .transpose()?
            .map(|c| c.tree())
            .transpose()?;
        let their_device = theirs
            .author()
            .name()
            .map(str::to_owned)
            .unwrap_or_default();
        let their_device = if their_device.trim().is_empty() {
            "other device".to_owned()
        } else {
            their_device
        };
        let names = Names {
            their_device: &their_device,
            date: ctx.date,
        };
        let merged = merge_trees(
            &self.repo,
            base.as_ref(),
            &ours.tree()?,
            &theirs.tree()?,
            &names,
        )?;
        if merged.tree == theirs.tree_id() {
            // Everything we had is already in their version (a new device whose only change is
            // the attributes file, say): take theirs as it is, without a merge commit.
            return self.fast_forward(&theirs, report);
        }
        let tree = self.repo.find_tree(merged.tree)?;
        let sig = self.signature(ctx.now_secs)?;
        let message = format!("Merge changes from {their_device}");
        let id = self
            .repo
            .commit(None, &sig, &sig, &message, &tree, &[&ours, &theirs])?;
        self.checkout_and_move(&tree, id, "merge")?;
        report.pulled = Pulled::Merged;
        report.merged = merged.paths;
        report.conflicts = merged.conflicts;
        Ok(())
    }

    fn fast_forward(&self, theirs: &Commit<'_>, report: &mut SyncReport) -> Result<(), Error> {
        self.checkout_and_move(&theirs.tree()?, theirs.id(), "fast-forward")?;
        report.pulled = Pulled::Updated;
        Ok(())
    }

    /// Writes `tree` into the folder, then moves the branch to `commit`.
    ///
    /// The checkout is the safe kind: a file the person changed since the last commit is not
    /// overwritten (the call fails with [`Error::Busy`] and the branch does not move).
    fn checkout_and_move(
        &self,
        tree: &git2::Tree<'_>,
        commit: git2::Oid,
        why: &str,
    ) -> Result<(), Error> {
        self.repo
            .checkout_tree(tree.as_object(), Some(CheckoutBuilder::new().safe()))?;
        let branch = self.branch_ref();
        self.repo
            .reference(&branch, commit, true, &format!("delu sync: {why}"))?;
        self.repo.set_head(&branch)?;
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
        let mut index = self.repo.index()?;
        index.add_all(
            ["*"],
            IndexAddOption::DEFAULT,
            Some(&mut |path: &Path, _spec: &[u8]| i32::from(is_temp(path))),
        )?;
        index.update_all(["*"], None)?;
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
