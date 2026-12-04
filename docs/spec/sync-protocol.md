# Sync protocol: the on-disk contract

Everything Delu Pad syncs is a plain file. Any tool that copies files between devices (Syncthing, iCloud, Dropbox, OneDrive, git you run yourself) works, and none needs a Delu account. This document is the contract that makes that safe: what the files are, what may be copied, and how two diverged copies are put back together. The built-in git sync and the later Delu Sync server follow the same rules, so a note ends up the same whichever way it travels.

Status: sections 1 to 6 describe code that exists and is tested (`delu-sync`, `delu-annot`, `delu-git`, `delu-native`). Section 7 (Delu Sync) is a draft for a later release; nothing implements it yet.

Sources of truth in code: merge rules in [`crates/delu-sync`](../../crates/delu-sync), event log in [`crates/delu-annot`](../../crates/delu-annot), git sync in [`crates/delu-git`](../../crates/delu-git), folder watcher in [`crates/delu-native/src/watch.rs`](../../crates/delu-native/src/watch.rs). See also [BRIEF §4](BRIEF.md).

## 1. What is in a vault

| Path | What | Sync it? |
|---|---|---|
| `**/*.md` | Notes. Plain Markdown, edited by splicing only the changed block, so other bytes stay as they were | Yes |
| `.delu/annotations/<note-id>.jsonl` | One append-only event log per note: margin notes, highlights, replies, dismissals | Yes |
| `.gitattributes` | Written by the app in a git vault (section 5) | Yes |
| Other files (images, PDFs, any attachments) | Not interpreted by Delu | Yes, kept as they are |
| `.delu-tmp-*` | Half-written files from an interrupted save | Never. Ignored by the file walk, the watcher and git sync |
| `.git/` | The repository | Never listed as vault content |

A note is tied to its annotations by an `id:` line (a ULID) in the note's frontmatter. The id is added the first time the note gets an annotation; notes without annotations are never touched. Renaming or moving a note keeps its id, so its log follows it. Other tools may rename files freely.

Paths are UTF-8, use `/` as the separator, and are relative to the vault folder. A path cannot climb out of the vault.

## 2. The annotation log

`.delu/annotations/<note-id>.jsonl` holds one JSON object per line, never edited in place, only appended to. Each line has a `type` (`created`, `replied`, `state_changed`, `reanchored`, `edited`, `deleted`), a unique `event_id` and a time `at` in Unix milliseconds. The current state of a note's annotations is the fold of its events in order of (`at`, `event_id`). Folding is deterministic, so every device that has the same set of events shows the same notes.

Rules a reader must follow:

- A line that does not parse is skipped when folding, not fatal (a half-written last line is expected sometimes).
- Unknown `type` values and unknown fields are ignored when folding, so newer versions can add events.
- Lines are never deleted, except by the explicit "delete" event.

### Compatibility rule: ignored is not the same as erased

A version that does not understand a line **ignores it when reading and preserves it when writing**. This is the whole rule, and it binds every writer of a log, not only the merge:

1. A merge never decodes a line into a program type and encodes it again. It copies the original bytes of the line, so unknown event types, unknown fields, key order, spacing and number formatting all survive.
2. A merge reads only two things from a line: the id (`event_id`; `eid` in the graph log) and `at`, an integer. A line that has both is *keyed*.
3. Keyed lines: one per id. If two lines share an id with different content, the smaller (`at`, then line bytes) wins, so every device picks the same one. They are written in (`at`, id) order.
4. Every other non-blank line (not JSON, truncated, no id, no integer `at`, a future format that moved the id) is kept as it is, one copy per distinct line, after the keyed lines in byte order.
5. Only blank lines are dropped. Every output line ends in `\n`.
6. The result is the same for (a, b) and (b, a), merging it again with either input changes nothing, and merging three logs gives the same result in any grouping. It never produces a conflict.
7. A writer that rewrites a log (instead of appending) must start from the raw text of the file, never from the parsed events. Appending a new event never touches the lines before it.

Old and new versions therefore converge: an older Delu that merges a newer device's log hands every line it could not read back unchanged, and the newer device still sees its own events after the next sync. The one place two devices can lose information is two lines with the same id and different content, which should not happen because ids are unique; there the rule above picks the same winner everywhere.

**Merge: union by `event_id`**, as above. Implemented by [`merge_jsonl`](../../crates/delu-annot/src/raw.rs) in `delu-annot`, used by [`merge_annotation_logs`](../../crates/delu-sync/src/lib.rs) and by the graph decision log (`.delu/graph/relations.jsonl`, keyed by `eid`, `merge_logs` in `delu-graph`).

## 3. Merging two copies of a note

When two devices changed the same note, the merge needs the last version both had (the base), plus the two edits. [`merge_markdown(base, ours, theirs)`](../../crates/delu-sync/src/markdown.rs) does a block-aware three-way merge:

1. The note is split into Markdown blocks (heading, paragraph, list, quote, code, table, callout, and so on). A block changed on one side only is taken from that side. Blocks neither side touched keep their exact bytes.
2. If both sides changed the same stretch of blocks, the text is merged word by word, so two edits that do not overlap, even inside one paragraph, both survive.
3. Only overlapping edits are a conflict: the same words, a block deleted on one side and edited on the other, or different insertions at one spot.
4. Frontmatter is merged key by key. List values such as `tags` merge as sets. A property both sides changed keeps this device's value in the frontmatter, and both values go into the callout below.
5. If the three versions do not share one line-ending style, the merge runs on LF text and the result uses the line endings of this device's copy.

### The conflict callout

A conflict never puts tool markers in the note. Both versions stay in the note as an Obsidian callout, so the note is still valid Markdown in every editor:

```markdown
> [!conflict] Edited on two devices
> Keep the version you want, then delete the other one and this callout.
>
> **This device**
>
> Our paragraph.
>
> **Other device**
>
> Their paragraph.
```

The merge also reports where each callout is (byte range in the merged text), the base, and both versions, so the app can show a banner and a merge view.

### The conflict copy

When a merge leaves a callout, the other device's whole note is also kept beside the original, so nothing is lost even if someone deletes the callout:

```
<folder>/<name> (conflict <YYYY-MM-DD> <device>).<ext>
```

`<device>` names the device that made the other version, `<date>` is the day of the sync. Characters that file systems reject (`/ \ : * ? " < > |` and control characters) become `-`, and an empty device name becomes `device`. If that name is already taken, the device part gets a counter (`laptop 2`) so no earlier copy is overwritten. Example: `Essays/Plan (conflict 2026-12-04 laptop).md`. Implemented by [`conflict_copy_name`](../../crates/delu-sync/src/strategy.rs).

BRIEF §4.4 now uses the same form.

## 4. Rules per file, the same for every method

| File | Rule |
|---|---|
| `.md` notes | Three-way merge (section 3). Conflict: callout in the note, plus a conflict copy of the other device's version |
| `.delu/annotations/*.jsonl` | Union by `event_id`, lossless (section 2) |
| `.delu/graph/relations.jsonl` | Union by `eid`, lossless, same rule (section 2) |
| Anything else | Keep both: this device's file stays at its path, the other device's goes to a conflict copy beside it |
| One side deleted, the other edited | The edit wins and is kept. The person is told, nothing is deleted |
| One side changed, the other did not | Take the changed side. A deletion counts as a change |
| Both sides made the identical change | Take it |
| No common ancestor (two vaults that started apart) | Merge as if both sides had added every file, with an empty base |

A path is classified by [`classify`](../../crates/delu-sync/src/strategy.rs): `.md` (not a dot-file) is a note, `.jsonl` under `.delu/annotations/` is a log, everything else is "other".

If a note is not valid UTF-8, or a file is binary, it is treated as "other".

### Conflict copies made by other tools

A folder-sync tool that cannot merge leaves a copy next to the original. Delu recognises these names and finds the file they belong to, so the app can offer the same merge view (the base is unknown, so it is a two-way merge that keeps both versions):

| Tool | Name | Original |
|---|---|---|
| Syncthing | `name.sync-conflict-20261204-101500-ABCDEFG.md` | `name.md` |
| Dropbox | `name (conflicted copy).md` or `name (Ann's conflicted copy 2026-12-04).md` | `name.md` |
| Delu | `name (conflict 2026-12-04 laptop).md` | `name.md` |

[`detect_conflict_copy`](../../crates/delu-sync/src/detect.rs) does the recognising; `SyncBackend::conflict_copies` lists them in a git vault. The merge view itself belongs to the app (`apps/delu-pad/src/delu_sync/`; `delu_sync::find_conflicts` and `resolve_conflict` read and clear the callouts).

## 5. Built-in git sync

An optional switch. The app commits after 2 minutes without edits and on quit, then pulls and pushes to any remote the person chooses (GitHub, Gitea, Forgejo, a server of their own). The person never sees a git word: no "commit", "branch", "rebase" or conflict markers appear in the UI or in a note. Errors have plain-English messages (`Error::user_message`).

**Repository.** The vault folder itself is the repository (a repository further up the tree is never used). A fresh folder is initialised with branch `main` and remote `origin`. An existing repository keeps its current branch.

**`.gitattributes`.** The app makes sure it holds the line below, appending it to an existing file and never duplicating it. It lets git itself union annotation logs for anyone who runs git on the folder by hand:

```
.delu/annotations/*.jsonl merge=union
```

**Commits.** One commit holds every change since the last (new, edited and deleted files, minus `.delu-tmp-*`). The author is the device name, the time is passed in by the caller. Nothing is committed if nothing changed. Debounce: [`CommitDebounce`](../../crates/delu-git/src/debounce.rs), 120 s after the last edit, and immediately on quit if anything is pending.

**Sync.** One call does, in order:

1. Commit pending edits.
2. Fetch the remote branch.
3. Integrate:
   - remote empty, or we are ahead: nothing to take;
   - the remote is ahead and we have nothing it lacks: fast-forward (files are updated);
   - both sides have new commits: merge **with Delu's rules, path by path** (sections 3 and 4) on the trees of the two heads and their common ancestor. Git's own merge is never used, so there are no conflict markers. The result is a merge commit with both heads as parents, then the folder is updated;
   - if the merge result equals the remote's version (our only change was already there, such as the attributes file on a new device), the remote head is taken as it is, with no merge commit.
4. Push. If the remote moved in between (someone pushed), start again from step 2, up to 3 times, then report "changed while syncing".

The folder is updated with a *safe* checkout: a file the person changed since step 1 is never overwritten. The sync stops with "files changed while syncing" and can simply be run again. Renames are not detected: a rename is a delete plus an add, and the "edit beats delete" rule keeps the content either way.

**Report.** Each sync returns what it did: the commit made, whether anything came in (nothing, updated, merged), whether it pushed, which notes were merged and which files need a look (kind: same text edited on both, file edited on both, edited and deleted) with the path of any conflict copy. The conflict banner reads this.

**Credentials.** Never in the repository, never in a settings file, never in an environment variable.

| Remote | Credential | Where it comes from |
|---|---|---|
| HTTPS | Access token | `SecretStore` key `git-token:<host>` (the OS keychain on desktop), sent as the password with a user name from settings (default `git`) |
| SSH | SSH agent | The running agent (`SSH_AUTH_SOCK`, Pageant). Tried once per operation |
| SSH | Private key | `SecretStore` key `git-ssh-key:<host>` (PEM text, no passphrase). Tried once, then the agent |
| Local path | none | Used by the tests, against temporary bare repositories |

`<host>` is the remote's host name in lower case. Each credential is offered at most once per operation, so a wrong token ends in "sign-in was refused", not a retry loop.

**Platforms.** Native only (desktop and Android). The web build has no git sync because git hosts send no CORS headers. A browser vault is synced by the folder it was opened from, or by Delu Sync later.

## 6. External folder sync and the watcher

With Syncthing, iCloud, Dropbox and the like, the app does not merge anything itself on arrival; the other tool puts files in the folder. The app:

- watches the folder (debounced, about a second) and re-reads what changed; notes changed by another program are re-indexed and their annotations are **re-anchored** from the old text to the new text, using the same anchoring rules as for the app's own edits. Nothing is written to the note;
- re-reads the whole folder on start and whenever the watcher reports lost events;
- recognises conflict copies from those tools (section 4) and offers the merge view.

[`VaultWatcher`](../../crates/delu-native/src/watch.rs) reports changed and removed paths, skipping `.git/` and temporary files. On Android the shared-folder API cannot be watched, so a shared folder is re-read whenever the app opens; app storage plus built-in git is the recommended mode there.

## 7. Delu Sync (draft, not implemented)

Optional end-to-end encrypted sync with an open protocol and a self-hostable server. It carries the same files with the same merge rules; the merge happens on the devices.

- **The server sees** only random blob ids, sizes and times: no file names, no text.
- **Encryption:** XChaCha20-Poly1305. The key comes from a vault passphrase through Argon2id. Losing the passphrase loses the cloud copy; local files are unaffected.
- **Identity:** each device has its own key pair. A new device joins by scanning a QR code shown on a device already in the vault. No email and no password on the server.
- **API (draft):**

| Call | Meaning |
|---|---|
| `PUT /v1/blobs/{id}` | Store an encrypted blob under a random id |
| `GET /v1/blobs/{id}` | Fetch it |
| `GET /v1/changes?since={cursor}` | List blob ids added since a cursor, with a new cursor |
| WebSocket (optional) | Nudge: "there are new changes", so clients poll sooner |

- **Open questions before this is frozen:** how a vault manifest (path to blob id) is itself stored and merged; the blob envelope (nonce, key id, padding); conflict handling when two devices upload a new manifest; the cursor format. These will be settled when the server is built.
- **Do not double up:** if the app detects another sync tool working on a folder that uses Delu Sync, it warns the person.

## 8. Rules for anyone writing another client

1. Never rewrite a note you were not asked to edit. Change only the bytes of the block that changed.
2. Never delete a line from an annotation log. Append events; merge by union.
3. Never write conflict markers into a note. Use the callout and a conflict copy.
4. When in doubt keep both.
