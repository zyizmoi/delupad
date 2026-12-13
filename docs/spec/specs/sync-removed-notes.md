# Delupad: notes removed by sync go to the Trash — without trashing renames or live notes

*Status: root-cause spec, 13 Dec 2026. No product code in this change. Written because two
branches failed review for the same design flaw and the repo rule is that a fix loop gets a
root-cause spec first: `zyizmoi/sync-backup` (`trash_sync_deleted`, REVIEW-sync-backup.md
Round 2, Blocker R2-B1) and `zyizmoi/data-safety-fix` (`trash_removed_elsewhere`,
REVIEW-data-safety-fix.md, Blocker B1/H3). References to `file:line` are to main at
`9d095808` unless a branch is named. "Trash" below is the 回收站 (`trash/` +
`history-trash/`); "History" is `.delu/library/history/<id>/`.*

---

## 1. What exists today

### 1.1 Delu Sync (`delu-sync`) learns "a path vanished" per path, with no rename concept

- The planner is a pure per-path three-way decision over `base / ours / theirs` hash
  snapshots (`crates/delu-sync/src/planner.rs:152` `plan_paths`). Missing entries are
  deletions/additions. There is no rename or move outcome: a rename on the other device
  arrives as `TakeTheirs` at the new path (write) plus `TakeTheirs` with no remote entry at
  the old path (remove). One rule matters here: one side deleted and the other edited →
  the edit wins (`KeepOurs`, `PlannedConflict::EditedAndDeleted`,
  `planner.rs:185-189`; covered by `engine_harness::edit_beats_delete`).
- Applying a removal is `remove_path` (`engine.rs:1763-1803`): re-read the file, hash-check
  against the expected hash, call `HistoryHook::before_remove(path, old_bytes)`, then
  `remove_if_unchanged`. A hash mismatch or a refused hook leaves the file untouched and
  records `SkipReason::ChangedDuringRound`; the path stays dirty in the `RoundReport`.
  The hook contract (`engine.rs:86-98`) requires using the verified `old_bytes`, not
  re-reading the file.
- The synced set (`is_synced`, `engine.rs:428-470`) includes `.md`/`.xml` notes,
  `.delu/library/meta/*` shards and `trash/<id>.md` files, and excludes `history/`,
  `history-trash/`, `meta/*.tmp/`, `trash/index.json`, `local/`. So after a round, this
  device's merged meta already knows where the renaming device put each id — but nothing
  in the engine reads it; the engine is deliberately path-only.
- On main the app hook (`apps/delu-pad/src/delu_sync/dsync.rs:632-670` `AppHistory`)
  only snapshots: `before_remove` = `snapshot` (pinned-plain `snapshot_bytes` under the
  pre-round id from `store.ids_at(path)`). A note the round deletes simply vanishes from
  disk; the next `Store::list` rescan drops it from the index, and its History is left
  orphaned in `history/<id>/` — unreachable from the note list and from the Trash. That
  orphan is the problem both failed branches tried to fix.

### 1.2 Built-in git sync (`delu-git`) learns the same thing, even later

- `SyncContext` on main (`crates/delu-git/src/lib.rs:76-86`) has only `on_clash`; there is
  no pre-sync hook on main. `integrate` (`vault.rs:324-380`) either fast-forwards or plans
  a tree merge with the same `delu_sync::planner::plan_paths` (`merge_trees`,
  `crates/delu-git/src/merge.rs:149-172`), then `checkout_and_move` applies the tree with
  a safe checkout (`vault.rs:400-410`). No `find_similar` / rename detection anywhere in
  `delu-git` (grep: only `std::fs::rename` for temp files). A rename in the pulled tree is
  again delete-old + add-new at checkout time, and after checkout the old file is simply
  gone. The app glue (`apps/delu-pad/src/delu_sync/engine.rs:28-60` `sync_once`) snapshots
  clash pairs only.
- The `zyizmoi/sync-backup` branch adds `on_presync` (snapshot every affected path before
  checkout, refusal stops the sync with the branch unmoved) and a post-sync pass. That
  wiring is sound and is adopted in §3; only its trash predicate is wrong (§1.5).

### 1.3 What identifies a note across a rename today

| Identity | Where it lives | Survives a cross-device rename? |
|---|---|---|
| Carried id (uuid in merged meta) | `.delu/library/meta/<device>/<shard>.json`, synced | **Yes, if the renaming device was Delupad.** The rename writes the same id at the new path (`relocate`/`follow_title`, `store.rs:4518`, `4866`), the meta shards sync in the same round, and `begin_write` reloads them (`store.rs:4010-4060`). This is the strongest signal and the one both failed branches ignored. |
| Path id (`meta::path_id`, NFC → SHA-1 → uuid, `meta.rs:1745-1752`) | Derived from the path; used for v5 files with no carried record | **No.** A new path derives a new id (the `kept()` comment, `store.rs:4952-4957`, says so). Same path re-created → same id again. Case-only change → different id (case is not folded). |
| Inode (`file_ids`, `.delu/library/local/` per-device, never synced) | `store.rs:529-534`, matched in `list_with` (`5274-5315`) | Only for renames done outside Delupad **on this device** (Finder moves). A sync writes new files, so inodes do not cross devices. |
| Content hash (SHA-256 of plaintext) | Delu Sync manifest/base entries (`engine.rs:1738,1772`); git blob oid+mode folded into `FileState.hash` (`planner.rs:40-52`) | Detects rename-without-edit exactly; rename+edit changes it. `BlockId` (`model.rs:10`) is in-document only and front matter carries only `title`/`delu-title` (`markdown.rs:1930`) — neither identifies a note across files. |

Consequences that already work and must not regress: a rename/move **inside** Delupad keeps
the id, hence keeps History (`history/<id>/` is keyed by id, `versions.rs:42-53`), pins,
order and links. A rename on another Delupad device keeps the id via synced meta, so on
this device a rescan finds the same id at the new path and History follows — **provided
nothing moves `history/<id>` away**, which is exactly what both failed branches do.

### 1.4 History, Trash, pins (main)

- History: `.delu/library/history/<id>/<ms>-<hex>.md|xml` (+ `.name` labels), directory is
  its own index (`versions.rs:1-3`). `move_to_trash` moves files one by one to
  `history-trash/<id>/` (`versions.rs:381-387`); `purge` deletes that directory
  (`versions.rs:395-407`).
- Trash: `Store::delete_many` → `trash_many` (`store.rs:6746-6912`) takes `begin_write()`,
  writes the Trash record (`write_trash`) **before** moving any file, renames
  `rel → trash/<id>.ext`, calls `versions::move_to_trash`, removes the id from the index,
  and saves. A failed move leaves the un-moved remainder indexed and un-trashed.
  Expiry/purge are the only paths that call `versions::purge` on `history-trash/<id>`:
  `list_trash` expiry (`store.rs:7086-7115`, after `trash_days`) and `purge_many`
  (`store.rs:7385-7430`, which also writes the v6 `purged` tombstone). **History therefore
  outlives the note exactly as long as its Trash entry does — unless something puts a live
  note's id into `history-trash`, after which expiry destroys a live note's History.**
- Pins (on `zyizmoi/sync-backup` only, not main): `<snapshot>.pin` sidecars with reasons;
  throttled, capped, demote-not-delete (commits `9f57c6f6`, `fa79ec0e`), `fit_budget(now)`
  (`b69914b5`), temp-file rejection (`c65d6037`), and `p-<sha256(path)>` path snapshots
  with a `path.txt` origin for files with no id (`47339516`). §3 lands these first.

### 1.5 The two failed attempts, and why both are the same bug

| | `zyizmoi/sync-backup` (`trash_sync_deleted`, `47339516`) | `zyizmoi/data-safety-fix` (`trash_removed_elsewhere`, `719dd680`) |
|---|---|---|
| When | Delu Sync: inside `before_remove`, after the snapshot, **before** `remove_if_unchanged`. Git: after the pull, for every affected path that no longer exists (`engine.rs:69-77`). | Inside `before_remove` only, before the engine's delete lands. |
| Resolves the note by | Pre-round id at the old path | Path via `sync_path_id` → `ids_at` on a **stale** in-memory index (`store.rs:6172-6195` on that branch), then `delete(&id)` |
| Trash content | Copy of newest presync-pinned snapshot; History → `history-trash`; index id removed; **no `begin_write`** | Ordinary `delete()`: moves the **live file** to Trash, History → `history-trash`, under `begin_batch` |
| Rename on other device | Old id trashed + History moved out; note live at new path with empty History; Trash expiry purges that History forever (R2-B1 scenario 1) | Worse ordering: `delete`'s `begin_write` reloads the just-synced meta, the id now points at `New.md`, so **the renamed live file itself** is moved to Trash (reproduced in the review's scratch test). B1 on this branch. |
| Delete does not land (`Changed`/`UnwritablePath`) | Note already trashed; index dropped; History in `history-trash` under a possibly-live id (R2-B1 scenario 2) | Note already trashed with whatever is on disk now (ignores `old_bytes`); `remove_if_unchanged` then returns `Ok(NotFound)` and the edit-beats-delete rule never runs |
| Concurrency | Second `Store`, no lock | Hook store lists the whole library per round; `begin_batch` papers over the stale index |

Shared root cause, in one sentence: **both decide "deleted" from a vanished path, at hook
time, before the round has landed and before the synced meta that would prove a rename has
been re-read — when "deleted" is a property of a note id after the round, not of a path
before it.**

## 2. The rule

### 2.1 Established practice, and what Delupad takes from each

- **Git stores snapshots, not renames, and detects renames after the fact** by pairing a
  deleted path with an added path: exact-content first, then a similarity index (default
  50% unchanged) — `git diff --find-renames` / diffcore-rename
  (<https://git-scm.com/docs/diff-options>). Delupad adopts the *shape* (pair vanished
  with appeared, exact before similar, threshold below which it is delete+add) but puts a
  stronger first tier in front of it: a carried note id, which git does not have.
- **Path-based syncs (Syncthing) treat a rename as remove + add** and reuse content by
  hash; conflicts are kept as copies, never silently merged into a delete
  (<https://docs.syncthing.net/users/syncing.html>). Delupad's engines already behave this
  way; the spec's job is to stop the *Trash* layer from pretending remove+add must mean
  delete.
- **Consumer syncs keep remotely-deleted items recoverable for a window, separately from
  the live tree:** Dropbox's deleted-files recovery and iCloud Drive's Recently Deleted
  (30 days) hold a copy that a later move/rename does not create
  (<https://help.dropbox.com/en-us/delete-restore/recover-deleted-files-folders>,
  <https://support.apple.com/en-us/111763>). Delupad's Trash is that window; it must be
  entered only by a confirmed delete, and its expiry must never be able to reach a live
  note's History.
- **Obsidian Sync** keeps per-file version history plus a Deleted files view with restore
  to the original location, retained 1 month (Standard) / 12 months (Plus); a deleted
  file's history stays viewable after the file is gone
  (<https://obsidian.md/help/sync/version-history>). Obsidian is path-keyed, so its
  "deleted or renamed file" history is exactly the unreachable-copy problem of §1.1.
  Delupad's id-keyed History is stronger; this spec keeps it that way by never keying any
  post-round decision by path alone.

### 2.2 Classification: id first, exact content second, similarity third

After a round has landed (§2.3), every note id that was indexed before the round is
classified exactly once:

1. **Live id → rename or move (never Trash).** If the id is live at any path in the fresh
   rescan — same path, new path, or under a moved folder prefix — the note was renamed or
   moved. Do nothing: the rescan has already left the index and `history/<id>/` attached
   to the new path. A folder move is not a separate case: each child id is classified on
   its own, and a folder entry with no live file of its own is left to the existing
   `kept`/empty-folder logic, never trashed by this pass.
2. **Exact-content pair → rename or move.** If the id is not live, but a file added by
   this round (present after, absent before, under a fresh path id) hashes byte-identical
   to the vanished note's pre-round bytes (the hook's `old_bytes` hash), it is the same
   note renamed/moved without an edit. Re-pair it: carry the old id (and with it History,
   pins, order) to the new path in the same write transaction, and do not trash. This
   tier covers external-tool renames that synced without meta, where tier 1 cannot fire.
3. **Similar-content pair → rename or move, only if unambiguous.** Otherwise pair by
   similarity (line-set overlap, §3.2) between vanished notes and added files of the same
   kind (`.md` with `.md`, `.xml` with `.xml`). A pair counts only if similarity ≥ 50%
   (git's default bar) **and** it is the unique best candidate for both sides. This tier
   covers rename+edit on the other device. Below the bar, or on a tie, the classification
   falls through to delete — matching git, where a >50% rewrite is delete+add and loses
   the rename link; here the loss is softened because the Trash copy and the pinned
   pre-sync snapshot both survive (§2.4), and ambiguous pairs are **not** trashed under
   the old id at all (§5): ambiguity reports, it does not guess with a purgeable action.
4. **No pair → true delete.** Only now does the note go to the Trash (§2.4), and only if
   it is still not live at apply time (rechecked under the lock).

Case-only renames: on a case-insensitive disk the walk returns one casing, so `Plan.md`
vanishing and `plan.md` appearing is one file whose string path changed case. Pair
vanished/added candidates whose paths are equal under Unicode lowercase folding **before**
tiers 2–3, carry the id, and keep the on-disk casing. On a case-sensitive disk the same
pair is an ordinary two-path rename handled by the tiers. (Path ids are case-sensitive
SHA-1s, §1.3, so without this step tier 1 would miss and tiers 2–3 would have to guess.)

Delete-then-recreate at the same path: if the path is live again after the round, the
*path* did not vanish — classify by id. Under a path id (v5 unmanaged) the id is the same,
tier 1 fires, History follows (this is today's behaviour and it is correct). Under a
carried id deleted on the other device and a genuinely new note created at the same path,
tier 1 does not fire for the old id and tiers 2–3 decide whether the new file is its
rename-successor or a new note; if neither, the old id is a true delete and the new file
is untouched. The v6 `gone`/`revive` tombstone machinery (`store.rs:5786-5850`) keeps
working unchanged underneath.

### 2.3 Timing: snapshot in the hook, decide after the round

- **In the hook (`before_remove` / git `on_presync`): snapshot only.** Take the pinned
  pre-sync snapshot from the verified `old_bytes` (never re-read the file), record a hint
  (`path`, content hash of `old_bytes`, id resolved pre-round if one was handy), and
  return. No Trash write, no index mutation, no History move. A refused snapshot still
  refuses the write/delete exactly as today — that path simply did not vanish.
- **After the round lands:** the app glue runs the shared pass (§3) **before any other
  rescan/list of the library**, through the app's shared `Store` where one exists. The
  pass itself performs the rescan under `begin_write()`, so meta_sync'd renames are
  visible and no concurrent writer (second `Store`, peer window) can interleave — every
  Trash/index write in Delupad goes through `begin_write`, and this pass is no exception
  (fixing R2-B1's unlocked write).
- If the round's delete did not land (path in `skipped_dirty`, or git checkout refused),
  the file is still live in the rescan, tier 1 fires, and the pass is a no-op for it.
  The edit-beats-delete outcome (`KeepOurs`) needs no special case: nothing was removed,
  so nothing is classified.
- A pass failure after a landed round never turns the round into an error (the pull is
  already committed; reporting failure would misstate what happened). It logs, surfaces
  in the report (§3.2), and is retryable: ids whose trash apply failed stay indexed with
  their History in `history/<id>/`, so the next round's pass re-derives the same diff and
  retries. Hints are evidence for tiers 2–3, not the trigger; the trigger is
  indexed-before vs live-after under the lock, which makes the pass idempotent and safe
  to run even with no hints (git merge paths, resumed rounds).

### 2.4 History follows the note; the Trash entry is made after the delete lands

- Rename/move (any tier): History stays in `history/<id>/`, untouched. Nothing is moved,
  copied or purged. (Tier 2/3 re-pairing changes only the index path for that id.)
- True delete: the file is already gone, so — unlike interactive `delete_many`, which
  renames the live file — the Trash file is **written** from the newest pinned pre-sync
  snapshot whose hash equals the hint hash (falling back to the newest History snapshot;
  if neither exists, no Trash entry is created and the report says so — the orphaned
  History is kept, not purged; see §5). The apply order mirrors `trash_many`'s crash
  contract: Trash record persisted first, then the file written atomically, then
  `versions::move_to_trash(<id>)`, then the index id removed, then one save. Any step
  failing rolls that id back (record and file removed, History left in `history/<id>/`,
  index entry kept) and the pass continues with the other ids, reporting the failure —
  the same "a page that cannot go is a warning and the others still go" semantics as
  `delete_many` (`store.rs:6742-6745`).
- From then on the note is an ordinary Trash entry: restore brings file and History back
  together (`restore_from_trash`, `versions.rs:388-394`), and expiry/`purge_many` purge
  `history-trash/<id>` only for ids actually in the Trash. The pass never calls
  `versions::purge` and never writes a v6 `purged` tombstone for a live id.

### 2.5 Scope

- In scope: v5/v6 library notes (`.md` and DocxXML `.xml`) in non-local index entries.
  Folders: never trashed by this pass (children decide individually). 本机文件 (`Meta::local`):
  never — the library does not own the file. Attachments and sidecars: pinned `p-` path
  snapshots only (sync-backup's `path.txt`/`path_snapshots` restore route), never Trash
  entries pretending to be notes.
- Flat (pre-v5) libraries: out of scope for this pass. Their index is not in the synced
  set (`index.json` is excluded by `is_synced`), so there is no cross-device identity to
  classify with; they keep today's snapshot-only behaviour. Revisit only if flat libraries
  gain synced identity.

### 2.6 Interplay with the mass-delete guard

`zyizmoi/data-safety-fix` adds `mass_delete_refused`/`MassDeletePaused` (commit `9eaf91af`),
which currently breaks `engine_harness::edit_beats_delete` (`MassDeletePaused { deletes: 1,
base: 1 }`, REVIEW-data-safety-fix B2): deleting the only note in a small library can
never sync. This spec adopts the guard with a floor, as a condition of landing (§3.3):

- The empty-scan rule (`local_present == 0 && base > 0`) pauses a round only when
  `base` exceeds a small floor (decision D2, §4: 8 synced paths). Below the floor,
  deleting everything is a legitimate user action and proceeds.
- The guard is evaluated by the engine before applying; a paused round applies nothing,
  so the post-round pass sees no diff and does nothing. The pass must not run its Trash
  apply for paths from a paused round's hints — with §2.3's rescan-trigger design this
  falls out naturally (nothing vanished), and the test in §4 pins it.
- `edit_beats_delete` must pass **unchanged**: base 1 is below the floor, and the
  planner's edit-wins rule keeps the file, so no pause and no trash.

## 3. One shared module, and how each branch adopts it

### 3.1 Where it lives

`crates/delu-doc/src/sync_removed.rs`, inside the store's own crate: classification needs
index/meta internals (`begin_write`, rescan, `trash_many`'s writers, versions) that must
not be reimplemented in the app, and both engines stay path-only and note-agnostic (core
crates carry no note/History policy; `delu-doc` already owns Trash and History). The app
glue in `apps/delu-pad/src/delu_sync/` only collects hints and calls the pass; neither
failed branch's app-level trash logic survives.

### 3.2 API and invariants

```rust
// crates/delu-doc/src/sync_removed.rs
/// Evidence recorded in the sync hook, before the round landed.
/// Advisory only: classification re-derives identity under the write lock.
pub struct VanishedHint {
    pub path: String,
    /// Hex SHA-256 (delu-sync) / folded hash (git) of the verified pre-round bytes.
    pub content_hash: String,
    /// Id resolved pre-round, when the hook store had one. May be stale; never trusted alone.
    pub id: Option<String>,
}

#[derive(Debug, Default)]
pub struct RemovedReport {
    /// Ids moved to the Trash (true deletes), with the path each had.
    pub trashed: Vec<(String, String)>,
    /// (id, new path) re-paired by tier 2/3 or case-folding.
    pub renamed: Vec<(String, String)>,
    /// Ids with an ambiguous similarity pairing: reported, not trashed, not re-paired.
    pub ambiguous: Vec<String>,
    /// (id, why) applies that failed and rolled back; retried next round.
    pub failed: Vec<(String, String)>,
}

/// Pure classification over before/after snapshots (no disk, no Store):
/// unit-testable without a library. Similarity is a line-set overlap
/// (Jaccard over hashed lines, threshold 0.5, unique-best required);
/// exact-hash and case-folded pairs are resolved before it.
pub fn classify(before: &[(String, String)], after: &[(String, String)],
                hints: &[VanishedHint], /* hashes/lines for vanished+added */ ...)
    -> Vec<Classification>;

impl Store {
    /// Post-round pass. Takes begin_write(), captures indexed-before,
    /// rescans, classifies (§2.2), applies true deletes (§2.4) and
    /// tier-2/3 re-pairings, saves once. `now_ms` is an input (core rule).
    pub fn finish_sync_removed(&mut self, hints: &[VanishedHint], now_ms: u64)
        -> Result<RemovedReport>;
}
```

Invariants (each maps to a test in §4):

1. No id live at any path after the round is ever trashed, re-paired away, or moved to
   `history-trash` by this pass.
2. The pass writes nothing before its `begin_write()` lock, and rechecks liveness under
   the lock immediately before each Trash apply (a peer window may have revived the id
   between rescan and apply — the lock serialises this, the recheck proves it).
3. `versions::purge` is never called; `history/<id>` of a live or ambiguous id is never
   moved; a Trash entry is created only from bytes that exist (pinned snapshot or newest
   History snapshot), and an existing Trash entry for the id is kept, never overwritten
   (mirrors `delete_many`'s guard).
4. The pass is idempotent and hint-independent: running it twice, or with empty hints,
   second run is a no-op.
5. Similarity work is bounded by vanished×added counts in this round (never the whole
   library), reads only files already touched by the round, and allocates no library-wide
   structures (Constitution: latency/memory).

### 3.3 Landing order and per-branch adoption

**`zyizmoi/sync-backup` lands first.** It owns the final `versions.rs` (pins, budget,
demote-not-delete, `fit_budget(now)`, temp rejection, `p-` path snapshots) that
data-safety-fix's review H4 already recommends taking verbatim, and its git wiring
already has the right shape (`on_presync` recording affected paths, one shared store per
round, post-sync placement in `engine.rs`). Its post-round Trash *copy-from-snapshot*
approach is also the only one of the two that still works after the file is gone (§2.4).

On `zyizmoi/sync-backup`, in order:

1. Land the `versions.rs` fixes as-is (round-2 state minus R2-H1's demote fix, which is
   already `fa79ec0e`).
2. Delete `Store::trash_sync_deleted` and the in-hook call in `before_remove`
   (`dsync.rs:799-807` on that branch); `before_remove`/`before_overwrite` become
   snapshot + hint only. Replace the git post-sync loop (`engine.rs:69-77`) with one
   `finish_sync_removed` call through the already-shared store; add `begin_write` (it
   comes with the pass) and drop the second-store path.
3. Add `sync_removed.rs` + tests (§4). Keep `path.txt`/`path_snapshots` for sidecars.

On `zyizmoi/data-safety-fix`, after rebasing onto the landed sync-backup:

1. Drop `trash_removed_elsewhere`/`sync_path_id` and its round-1 copy of `versions.rs`;
   re-point its M4 pin wiring at the landed `versions.rs` (its own review's
   recommendation). Its F1–F5 fixes are unaffected and stay.
2. `AppHistory::before_remove` becomes snapshot + hint, identical to sync-backup's;
   Delu Sync rounds call `finish_sync_removed` after a landed round in `run_round`.
3. Fix the mass-delete guard with the §2.6 floor (B2), so `edit_beats_delete` passes
   unchanged. The guard itself stays on this branch; this spec only fixes its predicate.

Neither branch keeps a path-keyed trash entry point. If the two branches' other commits
conflict in `dsync.rs`/`store.rs`, the shared module wins: both rebase their remaining
work around `finish_sync_removed`, which is the single owner of the decision.

## 4. Tests

All run with `TMPDIR=$PWD/target/tmp` (the `top_folders` failure under a repo TMPDIR is
environmental). Classifier unit tests (pure, §3.2) plus store integration tests; app-level
tests for both engines' glue. `edit_beats_delete` runs unchanged and must pass.

| # | Case | Setup | Expected |
|---|---|---|---|
| 1 | Rename on other device (Delu Sync, meta lands first / remove lands first) | A renames `Old.md`→`New.md` in Delupad; B rounds, in both apply orders | B: note live at `New.md` with same id, History intact in `history/<id>/`, Trash empty, `history-trash` untouched |
| 2 | Rename on other device (git, fast-forward **and** merge) | Same through a bare repo, both integrate paths | As #1 |
| 3 | Move between folders | A moves `Plan.md` → `Archive/Plan.md` (and a whole folder move with children) | Live at new path, History follows, empty Trash |
| 4 | Rename + edit (small edit) | A renames and edits a few lines, syncs | Tier 3 pairs them (≥50%, unique): live, History follows, empty Trash |
| 5 | Rename + heavy rewrite (>50% changed) | A renames and rewrites most of the note | Classified delete+add per §2.2: old id in Trash with its History (restorable), new file live as a new note. Pinned pre-sync snapshot also present |
| 6 | True delete | A deletes the note; B syncs (both engines) | B: note in Trash under its real id with pre-delete bytes, History in `history-trash/<id>/`, restorable with History; index has no live entry |
| 7 | Delete fails mid-round | Person edits the file during B's round (`ChangedDuringRound`), and separately a forced `UnwritablePath` | File and newest text live, index entry and `history/<id>/` untouched, Trash empty; next successful round to the same delete then trashes it |
| 8 | Snapshot refused in hook | History folder broken for that note | Round skips the path dirty, file live, pass no-ops; nothing trashed |
| 9 | Delete, then re-create same path | A deletes `Note.md`; B syncs; A (or B) creates a new `Note.md`, B syncs again | Old id trashed at the delete round (tier 1 under carried id does not fire for the new file); after re-create the new note is live and never trashed; its History is its own. Sub-case path-id library: same path → same id → tier 1, History follows, no Trash entry |
| 10 | Case-only rename | `Plan.md` → `plan.md` on the other device; unit tests for the case-fold pairing run on any disk, integration where the FS is case-insensitive | Live at new casing with same id and History; empty Trash; never two notes |
| 11 | Two Stores / peer writer | Second `Store` (`open_at_as`) renames or revives the id after B's rescan but before apply (test hook at the §3.2 recheck) | Pass sees id live under the lock: no trash, no History move. Also: pass through a second Store respects the first's `begin_write` (no lost meta) |
| 12 | Mass-delete interplay | `engine_harness::edit_beats_delete` unchanged; guard tests at/under/over the floor (D2): base 1 delete-all proceeds, base > floor empty-scan pauses and applies nothing | Harness passes with no override; paused round produces no Trash entries; override path still syncs and then trashes true deletes |
| 13 | Ambiguous similarity | Two added files tie for one vanished note | Reported `ambiguous`, old id neither trashed nor re-paired; History stays in `history/<id>/`; both added files live untouched |
| 14 | Already trashed / repeated rounds | Delete syncs to B twice (replayed round), and a Trash entry already exists for the id | Second pass no-op; existing Trash entry and its bytes never overwritten |
| 15 | Fail mid-apply | Force the Trash file write to fail for one id of two deletes | That id rolled back (indexed, History in `history/<id>/`, no Trash record or file), the other trashed; failed id retried and trashed on the next round |
| 16 | Non-notes untouched | 本机文件， a folder entry, an attachment and a `.md` sidecar deleted by sync | Local file and folder entry untouched by the pass; attachment/sidecar get pinned `p-` snapshots only, no Trash note entry |
| 17 | Flat library | Pre-v5 library, note deleted by sync | Snapshot only (status quo); pass reports no classifications |

Owner decisions inside this spec (defaults chosen; overturning them changes numbers, not
the design): **D1** similarity threshold 0.5, unique-best required. **D2** mass-delete
floor 8 synced paths for the empty-scan rule. **D3** flat libraries out of scope (§2.5).

## 5. Edge cases and what never happens

Edge cases the implementation must handle explicitly:

- **Folder deleted on the other device with notes inside:** children classify
  individually (§2.2); each true-delete child is trashed as its own entry (its `root`
  recorded, as `delete_many` does for folder deletes), never via the folder entry.
- **Rename onto a path that was itself deleted this round** (swap): two vanished ids, two
  added files; tiers 1–3 pair by id/hash first, similarity only on leftovers, uniqueness
  required — a swap that cannot be proven lands in `ambiguous`, not in a guess.
- **Edit on this device vs delete on the other:** the planner keeps ours; nothing is
  removed; the pass sees the id live. The hook snapshot (if any) is an ordinary version.
- **Engine reports the round applied but the checkout/remove only partially landed**
  (kill mid-round): the rescan is ground truth; anything still on disk is live; anything
  gone classifies normally next pass. Kill-resume replays hints harmlessly (idempotent).
- **Clock skew:** post-round stamps come from `now_ms` passed in (sync-backup's
  `fit_budget(now)` fix); a future-stamped pin counts as young. Classification itself is
  time-free.
- **No bytes to trash from** (delete landed with no pinned snapshot and empty History —
  e.g. a note created and deleted between snapshots): no Trash entry, `ambiguous`-style
  report line, History (empty) left alone. Never invent file content.
- **Web/wasm:** the pass uses only `vfs`/store APIs that already build for
  `wasm32-unknown-unknown`; `cargo xtask core-wasm build` is part of the gate. No threads,
  no wall-clock reads inside `delu-doc` logic beyond its existing shims.

**What never happens** (invariants, each testable):

1. A live file is in the Trash. (No tier trashes a live id; the live-file move of
   `trash_removed_elsewhere` is deleted, not worked around.)
2. History is purged before its note — or at all by this pass. Purge stays reachable only
   through Trash expiry/`purge_many` on ids actually in the Trash.
3. A Trash entry is created before the delete has landed locally. Hook-time code creates
   snapshots and hints, nothing else.
4. A path alone decides anything. Paths appear only in hints (advisory) and in the
   case-fold pairing; every decision is re-derived by id under `begin_write`.
5. An unlocked or second-store Trash/index write. One shared store, one lock, rechecked
   liveness immediately before apply.
6. The edit-beats-delete outcome is overridden. If the planner kept ours, the file is
   live and tier 1 protects it; the pass has no opinion about merges.
7. An existing Trash entry is overwritten, or a `purged` tombstone is written for a live
   id. Both are guarded under the same lock.

### References

- Reviews: `REVIEW-sync-backup.md` Round 2 (R2-B1, R2-H1) and `REVIEW-data-safety-fix.md`
  (B1/H3, B2, H4), in the orchestrator review folders named in the header.
- Git rename detection (exact, then similarity, 50% default; renames are detected, not
  stored): <https://git-scm.com/docs/diff-options>.
- Syncthing sync model and conflict copies: <https://docs.syncthing.net/users/syncing.html>.
- Deleted-item recovery windows: Dropbox
  <https://help.dropbox.com/en-us/delete-restore/recover-deleted-files-folders>; Apple,
  <https://support.apple.com/en-us/111763> and Recently Deleted (30 days).
- Obsidian Sync version history and Deleted files restore:
  <https://obsidian.md/help/sync/version-history>.
- Code on main: `crates/delu-sync/src/planner.rs`, `crates/delu-sync/src/engine.rs`
  (`remove_path`, `is_synced`, `RoundReport`), `crates/delu-git/src/vault.rs` +
  `merge.rs`, `crates/delu-doc/src/store.rs` (`begin_write`, `delete_many`/`trash_many`,
  `list_with` rename following, `list_trash` expiry), `crates/delu-doc/src/versions.rs`,
  `crates/delu-doc/src/meta.rs` (`path_id`), `apps/delu-pad/src/delu_sync/dsync.rs`
  (`AppHistory`) and `engine.rs` (`sync_once`).
