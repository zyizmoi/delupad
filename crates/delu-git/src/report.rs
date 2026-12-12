//! What a sync did, for the app to show.

/// How a file that both devices changed was resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ConflictKind {
    /// Both devices changed the same part of a note. The note keeps both versions in a
    /// `> [!conflict]` callout, and the other device's whole note is kept beside it.
    SameTextEdited,
    /// Both devices changed a file that is not a note. This device's version stays; the other
    /// device's is kept beside it.
    FileEditedOnBoth,
    /// One device deleted the file while the other edited it. The edit was kept.
    EditedAndDeleted,
    /// The other device changed a file whose name is not valid UTF-8 (made on another system).
    /// Such files are not merged: this device's version stays. `path` shows the name lossily.
    NameNotUtf8,
}

/// A file the person may want to look at after a sync (the banner in the UI).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ConflictNotice {
    /// The file, relative to the vault.
    pub path: String,
    /// What happened.
    pub kind: ConflictKind,
    /// Where the other device's version was kept, if it was.
    pub copy: Option<String>,
}

/// What came in from the remote.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Pulled {
    /// Nothing new on the remote.
    #[default]
    Nothing,
    /// The remote was ahead and this device had no changes of its own: files were updated.
    Updated,
    /// Both sides had changes and they were merged with Delu's rules.
    Merged,
}

/// The result of one [`sync`](crate::SyncBackend::sync).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncReport {
    /// The id of the commit made for local edits just before syncing, if there were any.
    pub committed: Option<String>,
    /// What came in.
    pub pulled: Pulled,
    /// True if this device's changes were sent.
    pub pushed: bool,
    /// Notes that both devices changed and that were merged (cleanly or not), by path.
    pub merged: Vec<String>,
    /// Paths whose merged note keeps both versions in a clash pair.
    pub clashes: Vec<String>,
    /// Files that need a look: the banner lists these.
    pub conflicts: Vec<ConflictNotice>,
}

impl SyncReport {
    /// True if the person should be told something needs a look.
    pub fn needs_attention(&self) -> bool {
        !self.conflicts.is_empty()
    }
}
