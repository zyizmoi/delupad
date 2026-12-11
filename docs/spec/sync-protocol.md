# Sync protocol: the on-disk contract

Everything Delu Pad syncs is a plain file. Any tool that copies files between devices (Syncthing, iCloud, Dropbox, OneDrive, git you run yourself) works, and none needs a Delu account. This document is the contract that makes that safe: what the files are, what may be copied, and how two diverged copies are put back together. The built-in git sync and the later Delu Sync server follow the same rules, so a note ends up the same whichever way it travels.

Status: sections 1 to 6 describe code that exists and is tested (`delu-sync`, `delu-annot`, `delu-git`, `delu-native`). Section 7 specifies Delu Sync (not yet built); hosting, costs and the phased plan are in [specs/delu-sync-deploy.md](specs/delu-sync-deploy.md).
*Revised 11 Dec 2026 after the review: pairing now carries a long random secret in the QR and signed wraps (§7.2); recovery uses a generated recovery key, required (§7.2); forked manifests merge as a graph (§7.4); the merge base lives on the device (§7.4); blob writes are authorised before they land (§7.5); pulling never overwrites typing (§7.6); no live socket, no change-log pruning, no read cache in v1 (§§7.5, 7.8); `.delu/library/` decided per subfolder (§1). Slices re-planned in the deploy doc; slice 1 can start now.*

Sources of truth in code: merge rules in [`crates/delu-sync`](../../crates/delu-sync), event log in [`crates/delu-annot`](../../crates/delu-annot), git sync in [`crates/delu-git`](../../crates/delu-git), folder watcher in [`crates/delu-native/src/watch.rs`](../../crates/delu-native/src/watch.rs). See also [BRIEF §4](BRIEF.md).

## 1. What is in a vault

| Path | What | Sync it? |
|---|---|---|
| `**/*.md` | Notes. Plain Markdown, edited by splicing only the changed block, so other bytes stay as they were | Yes |
| `.delu/annotations/<note-id>.jsonl` | One append-only event log per note: margin notes, highlights, replies, dismissals | Yes |
| `.delu/library/format.json` | Library format marker and data epoch | Yes. Every device must agree on it |
| `.delu/library/meta/<device>/*.json` | Per-device library metadata (FORMAT 6 shards; FORMAT 5 `<device>.json` files). Each device writes only its own files | Yes. Per-device files do not contend |
| `.delu/library/trash/**` except `trash/index.json*` | Trashed documents | Yes. A delete travels with the note files |
| `.delu/library/themes/**` | Shared themes | Yes |
| `.delu/library/index.json`, `settings.json`, `.lock`, `history/`, `history-trash/`, `moving/`, `removed-assets/`, `migration.json*`, `before-folders-*/`, `local/<device>/`, `meta/*.tmp/`, `meta/*.json.single`, `*.corrupt-*`, `index.json.bak` | Per-device or transient state: derived index, this-device settings, locks, version history, in-flight moves and migrations | Never. Rebuilt locally or owned by one device; syncing them causes conflicts and churn |
| `.assets/thumbs/` | Generated thumbnails | Never |
| `.gitattributes` | Written by the app in a git vault (section 5) | Yes |
| Other files (images, PDFs, any attachments) | Not interpreted by Delu | Yes, kept as they are |
| `.delu-tmp-*` | Half-written files from an interrupted save | Never. Ignored by the file walk, the watcher and git sync |
| `.git/` (any `.git` path segment, at any depth) | The repository | Never listed as vault content |

A note is tied to its annotations by an `id:` line (a ULID) in the note's frontmatter. The id is added the first time the note gets an annotation; notes without annotations are never touched. Renaming or moving a note keeps its id, so its log follows it. Other tools may rename files freely.

Delu Sync and built-in git sync carry the same set: the rows marked Yes above, plus notes, annotation logs and attachments. Git sync today commits everything except `.delu-tmp-*`; bringing it onto this table travels with the shared manifest planner (§7.4), so the two tables cannot drift apart.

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

## 7. Delu Sync (specified, not yet built)

Optional end-to-end encrypted sync (**model A: whole encrypted files**). It carries the same files with the same merge rules (sections 1 to 6); the merge happens on the devices, never on the server. The server is a deliberately dumb store: encrypted blobs in, sequenced change list out. Anyone can write one (the protocol below is the whole contract), and the reference server is MIT and self-hostable. Hosting the reference implementation — Cloudflare Workers + Durable Objects + R2 on the owner's Free-plan account, the shared server core with its self-host adapter, costs at 1k/10k/100k vaults, and the phased plan — is [specs/delu-sync-deploy.md](specs/delu-sync-deploy.md). Model C (an encrypted operation log) may follow later; it reuses this section's pairing, encryption and server.

Decisions here that refine the BRIEF §4.4 draft, stated once:

- Blob endpoints are vault-scoped (`/v1/vaults/{vault_id}/blobs/{blob_id}`), not the draft's flat `/v1/blobs/{id}`: the server must route to one vault (for ordering and auth) before it can store anything.
- The vault key is a random 256-bit key, not derived from the recovery key. A generated recovery key (required, shown once at creation) derives a *wrapping* key (Argon2id) that unwraps the vault key from a small stored slot. Lose the recovery key and every enrolled device, and the cloud copy cannot be opened again; local files are unaffected. Random-key-plus-wrap is what makes device removal and later key rotation possible without re-encrypting every blob (§7.2).
- The draft's "vault manifest (path to blob id)" open question is settled in §7.4: immutable, encrypted, delta manifests, merged as a graph three-way on the devices. Sequence order is delivery order only.
- v1 has no live socket, no change-log pruning, no server read cache, no quotas machinery and no key-rotation screens (§7.8 lists what is later and what must stay). Sync runs on app start, focus return, edits settling, background and quit (§7.6).

### 7.1 Threat model

| Actor | What we assume | What stops them |
|---|---|---|
| Server operator, honest-but-curious or later compromised | Sees every stored byte, every request, every timestamp; may keep the data after deletion requests | End-to-end encryption (7.3): no file names, no text, no manifest readable server-side. Pairing is authenticated out-of-band, so the server cannot plant its own vault key on a new device (7.2). Deletion is best-effort against a malicious operator (7.5) and the copy says so |
| The host serving the web build | Serves the wasm that runs in the tab; a compromised or malicious host can serve code that reads the vault key from that tab's memory | Stated, not solved: a web session can only be as trusted as the code it loaded. Native devices are the roots: pairing and recovery enrol a web device once, and the web device's keys are non-extractable (7.2, 7.6). The consent copy says this in one sentence (7.7) |
| Network attacker | Reads, replays, injects, delays traffic | TLS everywhere, plus signed requests (7.5) and AEAD (7.3): a replayed or transplanted blob fails authentication |
| Another vault's user, or anyone who learns a `vault_id` | Knows the vault exists and its id | `vault_id` alone authorises no data call; every data call needs a signature from an enrolled device key. Two things are public to a `vault_id` holder by design: the recovery slot and the enrolment public key (§7.2). Without the recovery key they are useless, and recovery attempts are rate-limited (7.5) |
| A removed or lost device | Still holds the vault key and any ciphertext it already downloaded | Revocation stops all server access at once in v1: reads check the authoritative device record on every call (no read cache, 7.5). Nothing can protect ciphertext already copied: the copy in 7.7 says this plainly. Key rotation, when it ships, protects blobs written after it (§7.8) |
| Offline brute-forcer with a leaked server copy | Has the recovery slot and unlimited tries | The recovery key is 128 bits of generated randomness: there is nothing weak to guess. Argon2id (7.3) plus the random vault key are defence in depth, not the barrier |
| Traffic analyst (the server, or anyone who can see the connection) | Sizes, timing, counts, client IP | Limited, not eliminated (table below): padding, fixed-size chunks and edit batching shrink what leaks; IP addresses and online timing cannot be hidden from the server being used |

**Guaranteed:** file contents and file names stay confidential and tamper-evident against everyone except a device enrolled in the vault; a server that rolls history back, reorders it, or swaps blobs is *detected* by an up-to-date device (manifest parent chain + locally pinned head, 7.4) — detection, not prevention: a malicious server can withhold or delete data. A fresh device is anchored out-of-band at pairing: the approving device signs the head manifest id into the wrap the joiner accepts (§7.2).

**Not promised:** protection against a compromised device or operating system; protection against the host serving the web build (above); anonymity against the server operator; availability against a server that refuses to serve.

**What the server still sees, and the limits we put on each:**

| Metadata | How much it leaks | Limit |
|---|---|---|
| Blob sizes | Exact length, if unpadded | Plaintext padded to a multiple of 16 KiB (7.3); large files in fixed 1 MiB chunks, so size is known to the nearest chunk plus a padded tail |
| Times and counts | When syncs happen, how many blobs per sync, manifest frequency | Client batching: uploads happen on the existing 2-minute edit debounce, on background, on quit and on foreground — never per keystroke (7.6). Sync frequency still correlates with writing hours; accepted |
| `vault_id`, device public keys and fingerprints, device count | A stable pseudonym linking one vault's devices and requests together | Accepted: routing and auth need a vault id. Public keys are not user identities — no email, no account, nothing to join up with any other service |
| Manifest vs data blob | One bit per blob, from the authenticated envelope header (7.3) | Accepted: the change feed must tell clients which blobs are manifests. Nothing else about a blob's role is visible. Snapshot manifests carry their own kind byte (§7.3), an accepted second bit of the same kind |
| Client IP addresses | The server sees who connects and when | Accepted and stated in the copy (7.7). v1 keeps no socket open; the server sees connections only while a round runs |
| Approximate vault size and file count | Sum of blob sizes; manifest sizes track file count | Padding bounds the per-file leak, not the total. A user who needs this hidden needs a different tool; the copy (7.7) lists sizes and times as visible |

Server logs: the reference server logs no blob ids, no vault ids beyond what routing needs in memory, no IP addresses beyond a short-lived abuse counter (hashed, rotated daily), and no request bodies — ever. On Cloudflare the Worker sets `observability.logs.invocation_logs = false` in its Wrangler config and uses no Logpush: platform invocation logs record method and full URL, which contains ids the line above promises not to log (deploy doc §9). Operators of self-hosted servers choose their own logging; the reference binary's defaults are the spec (deploy doc §9).

### 7.2 Keys, pairing, rotation

Three kinds of key, three lifetimes, plus a recovery key that is shown once and never stored on a device:

| Key | What it is | Lives where | Lifetime |
|---|---|---|---|
| Device signing key (Ed25519) | Signs every request; identifies the device to the server | `SecretStore` (OS keychain native; non-extractable WebCrypto key in IndexedDB on web, §7.6) | Until the device is removed or reset |
| Device wrap key (X25519) | Receives the vault key during pairing, encrypted to it | Same slot | Same |
| Vault key `VK` (256-bit random) | Encrypts every blob and manifest (via HKDF, 7.3) | Wrapped copies only: per-device (in `SecretStore`), in the recovery slot, per-device at rotation (later, §7.8). Never on the server in the clear | One *key epoch*; rotation replaces it |
| Recovery key (128-bit random, generated) | Unwraps the recovery slot when no enrolled device remains | Shown to the person once at vault creation, printable. Never stored by the app, never sent anywhere | Until the slot is replaced |

Device private keys never leave the device. The server stores public keys and a scope field per device. In v1 every enrolled device is `admin` (§7.8 keeps finer scopes for later, and the field stays in the record so adding them needs no format change); a server breach leaks no usable credential, because requests are signed, not bearer tokens (7.5). The server also stores `enrol_pub`, the public half of an enrolment key derived from the recovery key's wrapping key (§7.2 recovery, review slice2 I1 — never from `VK`, so a removed device holding `VK` cannot re-enrol): a public half only, useless for signing or decrypting.

**Creating a vault (first device).** The device generates `VK`, its two key pairs, and a recovery key, shown once on a screen that says to keep it safe and offers print and save-as-file; creation completes only after the person confirms they kept it. It builds the recovery slot: an XChaCha20-Poly1305 envelope of `VK` under `HKDF(Argon2id(recovery_key, salt), "delu-sync-slot-v1")`, with the KDF parameters and salt stored alongside (at most 4 KiB total). Parameters are fixed at creation (64 MiB, 3 passes, 1 lane) and bound into the envelope AAD together with `vault_id` and `key_epoch`; clients refuse a slot whose parameters fall outside 16–256 MiB or 1–4 passes, so a tampered slot cannot downgrade the cost or stall the device. The server stores the slot and `enrol_pub` (Ed25519 public key derived from the recovery wrapping key by HKDF: `HKDF(wrapping_key, "delu-enrol-v1" || vault_id)` seeds the keypair — never from `VK`, so a removed device that kept `VK` cannot answer the recovery challenge) as opaque/public values. Only its public half is stored: unlike a hash of `VK`, it cannot answer the recovery challenge by itself, because recovery must *sign* with the private half, which only a client holding the recovery key can derive.

**Pairing a new device (an enrolled device present).** No account, no email. The pairing secret travels screen-to-camera in a QR, never through the server, and the server never receives the secret or any hash of it. Both directions of the pairing exchange are sealed messages keyed from that secret, and the approving device signs the vault-key wrap. A hostile server therefore cannot plant its own key: it cannot read, forge or retarget either sealed message, and it does not know the approving device's signing key.

1. Existing device: **Settings › Sync › Add a device** creates a pairing session on the server (signed request): a random 128-bit `pairing_id`. The server stores the id and a 10-minute expiry, nothing else about the session. The screen shows a QR carrying the frozen payload `delu-sync://pair?v=1&u=<server>&id=<vault>&p=<pairing>&s=<secret>&f=<fingerprint>` (§7.3): `v` is the format version (first parameter), `u` the percent-encoded server URL, `id`/`p` the Crockford vault and pairing ids, `s` a fresh **256-bit pairing secret** (base64url), and `f` the existing device's Ed25519 fingerprint. The payload is app-internal — scanned only by Delu, never handed to the OS or a browser — and decoding rejects unknown schemes, unknown or duplicated parameters, and any version but `1`. Scanning is platform glue (§7.6) and never the only path: step 6 covers manual entry.
2. The new device generates its key pairs and an ephemeral X25519 pair, derives `pair_key = HKDF-SHA256(pairing_secret, "delu-sync-pair-v1" || vault_id || pairing_id)`, and posts a sealed join message to the session: AEAD under `pair_key` over `{ed_pub, x25519_pub, eph_pub}`. The server stores the sealed bytes and cannot read them.
3. The existing device polls the session (signed), unseals the join message with the same `pair_key`, and shows the new device's name and key fingerprint on the approval sheet. Approval is the human step; it stays prominent (§7.6).
4. Approval (signed by the enrolled device) carries the wrap payload, sealed back the other way: `XChaCha20-Poly1305` of `(VK || key_epoch || head_manifest_id)` under a key from HKDF over both X25519 results (approver ephemeral × joiner ephemeral and × joiner static, review I2), then MACed under a key derived from `pair_key` with direction label `"delu-sync-pair-wrap-v1"` (review M3), and **signed with the approving device's Ed25519 key** over the whole payload including `head_manifest_id` and the joiner public keys in the signed prefix. The new roster entry (§7.4) rides in the next manifest the approving device publishes. The server promotes nothing server-side it cannot verify: it records the pending device record from the signed approval only after checking the approver's signature (§7.5), and deletes the session and, after delivery or 24 hours, the sealed payload.
5. The new device polls its join status (the server hands the sealed payload to whoever presents `pairing_id`; the payload is useless without the secret, the ephemeral private key and the new device's wrap key). It verifies, in order: the MAC under `pair_key`, the approver's Ed25519 signature against the fingerprint the QR carried, then unwraps `VK`. It pins `head_manifest_id` as its rollback anchor (§7.4) and enrols its own keys in the roster via its first manifest. The server learns: a device joined, when, and its public keys. Nothing else.
6. **Manual entry** (no camera): the existing device shows a short typed code instead of the QR — 8 decimal digits (`generate_manual_code`), shown beside its approver hello (its two public keys, the head manifest id and its PAKE message). Both devices run SPAKE2 over that code (identities in §7.3's frozen layouts; codes below 8 bytes are refused); the PAKE session key replaces `pair_key` for the join seal, and the transcript MAC covers both devices' public keys, `vault_id`, `pairing_id` and `head_manifest_id`, so the manual path authenticates the same facts the QR path does. Wrong codes fail the PAKE; attempts are rate-limited by the session expiry.

**Joining without any enrolled device (recovery).** The new device fetches the slot and `enrol_pub` — both are public to anyone holding the `vault_id`, stated plainly in §7.1 — derives the wrapping key from the recovery key the person enters, unwraps `VK`, and derives the enrolment key from that same wrapping key; a wrong recovery key fails AEAD authentication, indistinguishable from a damaged slot. It then enrols: the server issues a single-use 32-byte challenge, the device signs the fixed message `"delu-enrol-v1" || vault_id || challenge || ed_pub || x25519_pub` with that enrolment key (built and verified inside `delu-crypt`), and the server verifies against `enrol_pub` without ever holding `VK` or the recovery key. The recovered device enrols as `admin` (in v1 every device is), and recovery attempts are rate-limited hardest of all (§7.5) as an abuse bound, though a 128-bit key leaves nothing to guess.
The recovered device enrols with **no rollback anchor** (FM8): the recovery key proves the vault key, not the head, so its first round trusts the history the server presents — a hostile server can present a truncated history to a recovering device. Pairing (§7.2 step 4) remains the anchored path; recovery trades the anchor for regaining access.

**Removing a device.** An enrolled device signs a revoke; the server deletes the public keys at once. Reads and writes both stop immediately in v1, because every call checks the authoritative record (§7.5). The removed device keeps its copy of `VK` — revocation is a locked door, not an amnesia potion, and the Settings copy says so (§7.7). Removal also takes the device out of the roster in the next manifest the revoking device publishes.

**Key rotation (later; format fixed now, no screens in v1).** The design constraints are already in the formats, so rotation can ship without breaking joined or recovered devices: the envelope header carries `key_epoch` (§7.3); each epoch stores the previous `VK` encrypted under the new one (a key chain), so the current key opens every epoch; the device roster lives inside the encrypted manifests (§7.4), written by the approving or rotating device, and wraps go only to roster keys — never to a server-side device list, which a hostile server could extend. When rotation ships: an admin device generates `VK'` (epoch + 1), stores the chain link, writes a fresh snapshot manifest under the new key, wraps `VK'` to every roster device, replaces the slot and `enrol_pub`, and `PATCH /v1/vaults/{id}` takes an expected epoch and answers `409` on a race (two admins rotating at once). Rotation wraps are served by their own endpoints and kept until fetched. Until then, a lost device means: remove it, and the vault keeps working under the old key; blobs it already copied stay readable to it, and §7.7 says exactly that.

**What the vault key never does:** it is never derived from the recovery key alone (the recovery key only unwraps a random `VK` from the slot, so a leaked blob set is not an offline oracle for the recovery key), never sent to the server, and never stored unwrapped outside `SecretStore` and process memory.

### 7.3 Crypto envelope and crates

Every stored object (data blob or manifest) is one encrypted envelope:

```text
header (28 bytes, plaintext)        ciphertext
┌─────────────────────────────┐     ┌──────────────────────────────────┐
| version u8 | kind u8 | epoch u16 BE | nonce 24 B | XChaCha20-Poly1305 │
└─────────────────────────────┘     └──────────────────────────────────┘
```

Kinds are one registry in `delu-crypt`, covering vault and share objects so the two can never be confused:

| Domain (AAD label) | Kind | Meaning |
|---|---|---|
| `delu-sync-blob-v1` | 1 | Data blob (whole file or one 1 MiB chunk) |
| `delu-sync-blob-v1` | 2 | Manifest: delta or merge (§7.4) |
| `delu-sync-blob-v1` | 3 | Snapshot manifest: full file map (§7.4) |
| `delu-sync-blob-v1` | 4 | Secret bundle: small synced secrets between a vault's devices (share records, sharing spec §2.1). Never a vault file: git and folder sync must not carry these bytes |
| `delu-share-blob-v1` | 1 | Share note data blob (sharing spec §2.6) |
| `delu-share-blob-v1` | 2 | Share manifest (sharing spec §2.6) |

Other AAD/domain labels, also in the registry: `delu-sync-slot-v1` (recovery slot), `delu-sync-pair-v1` (pairing seal), `delu-sync-pair-wrap-v1` (pairing wrap MAC), `delu-enrol-v1` (enrolment key derivation and enrolment message), `delu-sync-keychain-v1` (key-chain links and rotation wraps, §7.2), `delu-sync-vault-wrap-v1` (per-device vault-key self-wrap in the secret store, slice 3). The caller states the expected kind (and with it the domain) when opening an envelope: `open` derives exactly that domain's subkey and refuses a header kind byte that differs from the expected kind before any key work — it never tries the other domain (review I1). Kind bytes 1 and 2 exist in both domains; 3 and 4 are sync-only.

- Plaintext (before encryption): `original_length u64 LE || content || zero padding to a multiple of 16 KiB`. Manifests pad the same way. Padding hides the exact length of small files inside a 16 KiB bucket; it does not hide that a 1 MiB chunk is full.
- Key: `HKDF-SHA256(VK, salt = none (zero salt), info = domain_label || key_epoch u16 BE)` — one subkey per epoch, the label being the kind’s domain label above. The 24-byte nonce is random per envelope, so nonce reuse needs a birthday collision in 2^96.
- AAD: `"delu-sync-blob-v1" || vault_id(16 B) || blob_id(16 B) || header[0..4]`. A blob transplanted to another vault or id, relabelled as a manifest, or moved across epochs fails authentication.
- **Sealed once, resent byte-for-byte.** A `PUT` is idempotent only for identical bytes, and sealing the same plaintext again draws a fresh nonce. So a client seals a manifest once, writes the sealed envelope to its state store, and resends those bytes after any failure; the nonce is never stored for reuse. For data blobs the client records `(path, plaintext hash, blob_id)` once the `PUT` is acknowledged; an unacknowledged blob gets a new id and a new nonce on retry, and `409` on a data blob means "pick a new id" (§7.5). `delu-crypt`'s seal therefore takes a `RandomSource` and the plaintext, and takes no nonce argument.
- **Unknown versions stop the push.** A client that meets an envelope or manifest version it does not know keeps the object, pulls what it can, stops pushing, and shows the existing "update this device" banner (§7.4). Old clients must never silently rewrite new objects.
- Integrity of the *set* (which envelopes belong to history) is the manifest parent chain (7.4), not the envelope alone.

**Frozen byte layouts (slice 1, `delu-crypt`; known-answer vectors in `crates/delu-crypt/tests/vectors.rs`).** Every format carries a version byte. Padding is the smallest multiple of 16 KiB at least `8 + len` (at least one bucket), and opening requires that minimal length and all-zero padding. **Recovery key text:** 28 Crockford-base32 characters grouped in fours with `-` — the 26-character id encoding of the 16 bytes (first character `0`–`7`), then a two-character checksum group holding the first byte of `SHA-256("delu-sync-recovery-v1" || key)` in the top 8 of 10 bits (low 2 bits of the last character always zero). Parsing accepts either case, `-`/whitespace separators, and the aliases `I`/`L`→`1`, `O`→`0`; a first character above `7`, set low bits, or a checksum mismatch fails closed. **Recovery slot (104 bytes at creation):** `version u8(1) | memory_kib u32 BE | iterations u32 BE | lanes u32 BE | salt_len u8 | salt | key_epoch u16 BE | nonce(24) | ciphertext(48)`, salt then nonce drawn from the `RandomSource`; AAD is `label || vault_id || epoch BE || memory BE || iterations BE || lanes BE || salt_len || salt || version u8(1)`, and the wrap key is `HKDF(Argon2id output, "delu-sync-slot-v1")` with a zero HKDF salt. Accepted salt lengths are 16–64 bytes. **Ids:** the 26-character encoding above, strict (no aliases), lowercase accepted. **Pairing join:** plaintext `version u8(1) | ed_pub | x25519_pub | eph_pub | name_len u16 BE | name` (name 1–128 bytes, no control characters), sealed as `nonce || ciphertext` with AAD `label || vault || pairing || 0x01` and cipher key `HKDF(pair_key, label || 0x01)` — the pair key itself is never used directly as a cipher or MAC key (review M3). **Pairing wrap:** plaintext `VK | key_epoch u16 BE | head_manifest_id` (50 bytes); approver ephemeral secret then nonce drawn in that order; transport `version u8(1) | approver_ed_pub | approver_eph_pub | joiner_ed_pub | joiner_x25519_pub | joiner_eph_pub | nonce | ciphertext(66) | mac(32) | sig(64)` (347 bytes), wrap key `HKDF(X25519(a_eph, joiner_eph) || X25519(a_eph, joiner_static), "delu-sync-pair-wrap-v1" || vault || pairing || joiner_eph_pub || joiner_x_pub || approver_eph_pub)` (review I2), inner AAD `… || 0x02`, MAC `HMAC(HKDF(pair_key, wrap_label || 0x02), label || vault || pairing || prefix)` and signature over `label || vault || pairing || prefix || mac` — the signed prefix covers all three joiner public keys, so every device (and the server, via `verify_wrap_signature`) can check exactly who was enrolled — verified in the §7.2 order (MAC, fingerprint, signature, unwrap). **Manual entry:** SPAKE2 identities are `vault || pairing` (joiner, side A) and `pairing || vault` (approver, side B); the code is 8 decimal digits (`generate_manual_code`, minimum 8 bytes enforced by both PAKE starts, case-folding normalisation); the approver hello is `version u8(1) | approver_ed | approver_x25519 | head_manifest_id | pake_len u16 BE | pake_msg_b` and carries everything besides the code; the join seals under `pair_key(PAKE key)` and the wrap under `HKDF(that, label || vault || pairing || head || joiner_ed || joiner_x || approver_ed || approver_x)` via `seal_wrap_manual`/`open_wrap_manual` (the manual path has no out-of-band fingerprint: the hello's approver key, the transcript MAC and the payload-head equality authenticate it). **Key chain link:** `version u8(1) | epoch u16 BE | nonce(24) | ciphertext(prev VK + tag)`, subkey `HKDF(new VK, "delu-sync-keychain-v1" || epoch BE)`, AAD `label || vault || epoch BE || version u8(1)`; a rotation wrap is `version u8(1) | rotator_ed_pub | eph_pub | nonce | ciphertext(epoch BE || VK) | sig(64)` (203 bytes), subkey `HKDF(shared, label || vault)`, AAD `label || vault || eph_pub`, signature over `label || vault || epoch || recipient_x_pub || prefix` by the rotating device — adoption (`adopt_rotated_key`) verifies the signer against the trusted roster, unwraps to the expected epoch, and requires the epoch's chain link to open to the key already held; there is no unauthenticated unwrap (review C1). **Request signing (§7.5):** the canonical string has no trailing newline; fields are validated (no control bytes, uppercase method, 22-character base64url fingerprint) and the origin is normalised (lowercase scheme/host, default port dropped, trailing slashes trimmed). **Pairing QR (slice 3, `delu-sync::qr`):** `delu-sync://pair?v=1&u=<percent-encoded server origin>&id=<vault Crockford>&p=<pairing Crockford>&s=<base64url secret>&f=<fingerprint text>`; decoding rejects unknown schemes, unknown or duplicated parameters, and any version but `1`. **Vault-key self-wrap (slice 3):** `version u8(1) | eph_pub | nonce | ct(epoch BE || VK)` under `HKDF(shared, "delu-sync-vault-wrap-v1" || vault)`, AAD `label || vault || eph_pub`, stored base64url in the secret store only. **History openness (§7.8):** none of the above closes the door on full history sync — kinds and labels extend by registry addition, every format carries a version byte, and unknown versions refuse closed while keeping the bytes.

| Primitive | Crate | Licence | Wasm |
|---|---|---|---|
| XChaCha20-Poly1305 | `chacha20poly1305` 0.11 (`default-features = false`, `alloc`) — already in the tree (`crates/delu-native/src/file_secrets.rs`) | MIT or Apache-2.0 | Pure Rust, `no_std`+alloc |
| Argon2id (recovery slot; fixed at creation 64 MiB, 3 passes, 1 lane, accepted range in §7.2) | `argon2` 0.6 (`default-features = false`, `alloc`) — already in the tree | MIT or Apache-2.0 | Pure Rust; salt bytes are supplied by the caller, so no getrandom feature is needed |
| HKDF-SHA256, HMAC-SHA256, SHA-256 | `hkdf` 0.12, `hmac` 0.12, `sha2` (workspace dep, 0.10) | MIT or Apache-2.0 | Pure Rust. The 0.12 line is the digest-0.10 line the workspace `sha2` already uses (and the one `spake2` 0.4 pulls), so the wasm graph keeps one `digest`/`sha2` version |
| Ed25519 signing (device identity, request signatures, signed pairing wraps) | `ed25519-dalek` 2, `default-features = false` + `alloc` | BSD-3-Clause | Pure Rust |
| X25519 (pairing and rotation wraps) | `x25519-dalek` 2, `default-features = false` + `static_secrets` | BSD-3-Clause | Pure Rust |
| PAKE for manual pairing entry — **SPAKE2, fixed in slice 1** (CPace remains the swap-out) | RustCrypto `spake2` 0.4, `default-features = false` (no `getrandom` feature; randomness comes through the `RandomSource` adapter), isolated behind a `ManualPake` trait in one `delu-crypt` module | MIT or Apache-2.0 | Pure Rust. **Not formally audited**; manual entry is the fallback to the QR path, whose 256-bit secret needs no PAKE |
| Random bytes, ids | A new `RandomSource` port in `delu-ports` (`fill(&mut [u8])`); adapters use the OS RNG native and WebCrypto on web. Core code takes bytes as inputs, per the workspace rule — no `getrandom` call inside a core crate | — | — |

All licences are already `allow`ed in `deny.toml` (MIT, Apache-2.0, BSD-3-Clause); `cargo deny check bans licenses sources` and the wasm size guardrail (`cargo xtask core-wasm build`, Constitution Article 1) are acceptance gates for the slice that adds them — byte cost is measured then, not guessed here. No crate with a build script, C dependency or `unsafe` beyond what the tree already carries is needed. Ring/rustls TLS stays in the platform HTTP adapters (the `delu-llm` precedent), never in the new core crate.

New core crate: **`delu-crypt`** (envelope, recovery slot, pairing seals and wraps, signature canonicalisation, the kind/AAD registry; pure functions over caller-supplied bytes and keys, `wasm32-unknown-unknown` clean, forbid-unsafe, thiserror error type, test vectors committed). Manifest planning and merging live in `delu-sync` beside the existing merge rules (7.4).

### 7.4 Data model: blobs, chunks, manifests, change log

**Blob ids** are 128 bits of randomness, Crockford-base32 encoded (26 characters), never ULIDs: a ULID's timestamp bits would hand the creation time to anyone who sees an id in a log. Ids are unguessable and carry no meaning; `vault_id` is the same 128-bit form. Collision handling is defined at PUT (7.5), not by hope.

**Whole file or chunks.** Two sizes, one rule:

| File | Stored as |
|---|---|
| ≤ 1 MiB (notes, annotation logs, `format.json`, most attachments) | One whole-file blob. A note is one blob, so a peer fetches a note in one request and the three-way merge (section 3) runs on the decrypted text |
| > 1 MiB | Fixed 1 MiB chunks, each its own blob, listed in order in the manifest entry. No deduplication in v1 (random ids + random nonces make equal plaintext chunks unequal ciphertext; the cost is stated in the deploy doc) |

Fixed chunks beat content-defined chunking here: notes are small, large files are mostly images/PDFs that change wholesale, and fixed chunks need no rolling-hash code in the core. A 1 MiB cap also keeps every PUT far inside every hosting limit (Cloudflare's 100 MB request-body ceiling, the 128 MB Worker memory ceiling, the `HttpClient` port's whole-body buffering — see 7.6) with room to spare. Maximum file size in v1: 1 GiB (1,024 chunk PUTs). The manifest entry records chunk ids, count, total plaintext size and a content hash (next paragraph).

**Manifest entries carry a content hash.** Each entry is `{"b":[blob ids],"sz":<total plaintext bytes>,"h":"<hex SHA-256 of the full plaintext>"}`. The hash lives inside the encrypted manifest, so it leaks nothing to the server. Clients compare hashes before any content merge: two sides that made the identical change are recognised without downloading either blob, a re-upload after a crash is told apart from a real conflict, and a device that lost its state can compare its local files against the snapshot map by hash alone.

**Manifests.** The manifest is the only mutable-looking thing in the system, implemented as immutable blobs plus a chain:

```json
{"v":1,"parents":["<manifest_id>"],"key_epoch":1,"at":<client ms>,
 "device":"<fingerprint>","device_name":"<name the writer shows in conflicts>",
 "upserts":{"Essays/Plan.md":{"b":["<blob_id>"],"sz":8123,"h":"<sha256hex>"}},
 "deletes":[]}
```

Snapshot manifests (envelope kind 3, §7.3) carry the full `files` map instead of `upserts`/`deletes`, the full device roster (`roster`: fingerprint, both public keys and name per device — the in-vault device list rotation wraps to, §7.2), and `parents`: the head manifest(s) the snapshot replaces (empty only for the creation snapshot). Naming its parents keeps the graph single-headed at a snapshot — the replaced heads stop being heads because the snapshot names them — while the chain *resets* along that ancestry: readers take the snapshot's map as-is and never replay behind it, and sealed manifests behind a snapshot every head descends from may be dropped locally. Pruning never breaks the fold: a snapshot's parents decide heads and reachability, not replay, and a reader treats the pruned parents of a kept snapshot as satisfied by the snapshot itself; when the pin falls behind a pruned snapshot it moves to that snapshot (Rollback detection below). A writer emits a snapshot when the delta chain exceeds 100 manifests or the reconstructed snapshot would exceed 8 MiB (the manifest envelope cap is 16 MiB, 7.5; a vault whose full snapshot alone exceeds that needs manifest sharding — a stated later revision, 7.8, triggered at roughly 20,000 files). Only the engine writes snapshots after creation; the creation snapshot is the only one a ceremony writes, and every later snapshot — roster changes included — is written by a round from the folded map with the folded heads as parents.

- A manifest is a **delta** relative to the snapshot a reader computes without it: for one parent, that parent's snapshot; for a merge manifest (two or more parents), the entry-merge of its parents' snapshots. `upserts` and `deletes` transform that base snapshot into the writer's snapshot, so a reader recomputing snapshots by parentage (next bullet) reproduces every writer's result exactly, whatever order the server delivered them in. A writer building a merge manifest therefore diffs against the merged parents' snapshot, never against the merged-with-local result alone.
- **Heads and forks: state is a graph, replayed by parentage — never by writer clock.** Define each manifest's snapshot recursively: a snapshot manifest's snapshot is its `files` map; a one-parent delta's snapshot is its delta applied to its parent's snapshot; a merge manifest's (two or more parents) snapshot is its delta applied to the *entry-merge of its parents' snapshots* (three-way against their common ancestor's snapshot, content-conflicting paths resolved by the writer and encoded in its delta, conflict copies included as upserts). A delta is therefore always relative to the snapshot a reader computes without that manifest, and every reader recomputes the same snapshots from structure alone — delivery order and `at` never decide a merge. The common ancestor is chosen from the graph structure only: among shared ancestors, one that is not an ancestor of another shared ancestor (maximal ones), smallest id breaking ties, the empty map when there is none; depth in the DAG may be used to find them but clock time never may. Entry-merge is exact so two readers agree before any delta applies: parents are taken in **id order**; with more than two parents the merge folds pairwise in that order against the one common ancestor of all of them; a path both parents changed differently carries the **first parent's entry** in the pre-delta merge (the writer's delta then encodes the resolution, including edit-beats-delete and merged texts). The head merge that resolves content conflicts is a pure function of the two heads: the first parent in id order is "ours", and the conflict-copy name comes from the other head's `device_name` and that head's `at` date — never the local clock or device — so two devices merging the same fork in the same round publish the same note. A merge manifest is published whenever the round merged heads and has anything to say (uploads, deletes, or a content resolution); an *empty* merge manifest (no upserts, no deletes) is published only when the folded heads' snapshots are not all equal — when they are equal and the round has nothing else to publish, no manifest is published, so two devices in step cannot trade empty merges forever. A *head* is a manifest no other manifest names as a parent; any device that sees more than one head merges them the same way **before it writes any file**, then publishes a merge manifest naming every head it merged as parents, its delta relative to that merge. A fetch that fails while resolving heads aborts the round before any write or publish; a resolution is never degraded silently (a failed fetch is not "binary"). No update is lost, because blobs are immutable and only manifest *entries* contend, and entry contention is exactly the three-way merge below.
- **The server never interprets a manifest.** The change feed (7.5) lists new blob ids in sequence order with their envelope `kind`; clients fetch manifest blobs, decrypt them, and fold the graph. The manifest PUT is the commit point of a sync round: data blobs uploaded before it are inert orphans until a manifest references them, so a crash mid-upload publishes nothing. Garbage collection, when it ships, is client-driven for the same reason: the server never reads a manifest to decide what is referenced (deploy doc §9).
- **Applying a remote state** is a three-way snapshot merge, using this device's last-synced snapshot as the base and the section 4 rules per path: rebuild `base`, `ours` (local files), `theirs` (merged remote snapshot); compare content hashes first — one side unchanged takes the other side, both sides hash-equal takes either; both-changed with different hashes goes through the content merge for its class — `.md`: `merge_markdown(base, ours, theirs)`; `.jsonl` logs: lossless union; `format.json`: epoch max; anything else: keep both (conflict copy, named with the writer's `device_name`). Deletion follows section 4 (edit beats delete; a told-about outcome, never a silent loss). Remote paths outside the §1 synced set are ignored entirely — never written, never deleted-from-base — and deletes are derived from the base (in the base, still in the remote, gone locally), never from "remote minus listing" alone. A path whose apply loses the hash race (§7.6) keeps its previous base entry and text and is excluded from this round's publish; it merges next round (round-transaction subsection below).
- **One path planner.** The per-path decision (one side changed, hash-equal, edit beats delete, copy naming with a counter, non-UTF-8 falls to keep-both) is a pure function over three hash snapshots in `delu-sync`, with text reached only through a loader the rules invoke for paths both sides changed — hash comparison decides first, so unchanged and one-sided paths never load content — and built-in git sync calls the same function (§5). Moving it out of `delu-git::merge_trees` (bound to `git2` objects, not wasm) is a prerequisite for the client slice, with the existing git tests as the regression suite. The planner reads the §1 synced set, `.delu/library/` rows included.
- **Unknown fields survive.** A reader keeps manifest fields it does not understand as raw JSON and writes them back unchanged on the next manifest it seals, so an older client never erases a newer client's per-entry field for the whole vault. A client that meets an unknown envelope or manifest version stops pushing and shows the "update this device" banner (§7.3); a device in read-only data-epoch state (§2, VERSIONING §6.3) pulls and never pushes.
- Rollback detection: a manifest names its parents by id, and each device pins `(head_manifest_id, cursor)` locally. A server that drops the newest manifests makes the pinned head unreachable from the presented history; a device that sees its pinned head go missing refuses to apply the presented history and says so in the status line. A *fresh* device has no pin yet: pairing anchors it, because the approving device signs the current head manifest id into the wrap (§7.2 step 4) and the joiner pins and reachability-checks it before applying anything. The ceremony persists the anchor with the device record at enrolment — the creation snapshot for the creator, the head signed into the wrap for a joiner — before any round runs, so a restart at any point keeps it. The pin then moves only at commits: the pull commit (when the fold has exactly one head), the push commit, and the resend commit; and to the newest snapshot when the pin falls behind a pruned snapshot.
- Renames are not detected (§5): a rename on one device and an edit on another can leave two files carrying the same `id:` line and sharing one annotation log. Same as git sync today; stated here so nobody is surprised, with a test in the client slice.

**Round transaction (slice 4 root-cause revision).** A sync round is two commits with a journal between them, never one save at the end:

- *Resend first is a push commit.* If the journal holds a sealed-but-unpublished manifest, the round opens by resending those exact bytes (then clears the journal ref on success) and only then pulls. On success the engine immediately commits that manifest as pushed: the pin becomes the resent id and the base becomes the resent manifest's own snapshot — its delta applied to the base it was sealed against, decoded from the sealed bytes it already holds — with base texts refetched by blob id when a later merge needs them. Later changes go in their own manifest. A sealed manifest is never silently replaced by a newer snapshot of different changes, and a base entry is never recorded for content no published manifest carries. Because the resent changes enter the base before planning, a local edit made after the failed push merges against the resent text, never against itself as a foreign version. A resend the server refuses blocks this round's push, not its pull: the round still pulls and pull-commits, publishes nothing, and the pending manifest stays journaled for the next round.
- *Pull commit, per path.* Planning writes an intent per path before touching files: `(path, resulting content hash, conflict-copy path if any, the remote entry the plan was made against)`, journaled in the state store. After the write (and its copy, planned as one unit with the path — if either write is refused the path is skipped whole), that path's base entry and base text are committed and the intent cleared — per path, not once at the end; the state itself is saved per batch and skipped when nothing changed (Bounded work). On start, an intent is honoured only when the new plan for that path has the same resulting hash and the same remote entry (and its copy, if any, hashes to the recorded copy entry), and is then committed without rewriting; any other intent is dropped and the path replans. An intent whose path needs no plan is committed or dropped at once, never kept across a round. A mid-apply kill or a failed fetch therefore never repeats a conflict: the conflict plan (path plus copy) is committed as one unit or not at all. Base after the pull: a path whose local hash equals the remote entry gets the remote entry as its base, plan or no plan; a merged or conflicted path gets the remote entry and the remote text as its base, so the applied result reads as a local change next round; a conflict copy gets no base entry until a manifest carries it. After every path, the engine saves the cursor (the page's verbatim `next_cursor` when the whole page was processed, otherwise the `seq` of the last row fully processed), the pinned head when the fold has exactly one head, and the roster. A path the apply skipped (typed during the round, hook refused, or a bad `sz` — below) keeps its previous base entry and base text and is excluded from this round's upserts and deletes; the next round replans it as base-vs-local-vs-remote. A base text is stored only in a commit (pull, push, or resend), keyed by its content hash so it cannot sit under the wrong entry, only from bytes that hash to its base entry, and checked on read; a mismatch is a lost base and resolves keep-both (§4), never a merge against invented text. The history hook always receives the bytes the guard hashed, read at apply time — never bytes from the stat cache — and runs after the guard passes. "Theirs" for planning always comes from the graph fold (or the exact head snapshot stored at the last pull commit), never from the base: the state holds both the base snapshot and the sealed graph, and a skipped path's remote entry survives in the graph even though its base entry was retained. The fold's cost is bounded (Bounded work): one running map per chain, one per head, one per common ancestor; with one head a round folds only the rows since the cursor onto the stored head snapshot.
- *Push.* Uploads are journaled before the first chunk PUT and progress is recorded per chunk; the sealed manifest bytes go to the sealed store before its PUT. Data blobs already acknowledged are skipped by `(path, hash, blob_id)`; a `409` on a data blob picks a new id (the orphaned first attempt is GC's problem, §7.8). The manifest PUT is the commit point: only on its success does the engine store the pushed snapshot as base and set the pin to the published manifest. A failed or stopped push therefore leaves the pull-committed base standing, local edits read as plain local changes next round, and no conflict is ever applied twice — the planner sees the applied result as its new base.
- *Stopped rounds* (unknown envelope/manifest version, §7.3) pull-commit what was fetched before the unknown row and apply it under the same skipped-path rule, then publish nothing. The cursor never advances past an unprocessed row.
- *Feed guards.* A page stops the loop when `next_cursor` does not advance or a page exceeds the requested limit; the stored cursor is the page's verbatim `next_cursor` when the whole page was processed, otherwise the `seq` of the last row fully processed. A page whose `next_cursor` revisits a cursor already seen this round stops the loop the same way. A manifest entry's `sz` above the 1 GiB file cap, or bytes that do not verify against `sz`/hash, costs that path (skipped, previous base kept) — never the round; entry bytes are verified before use, and no allocation is sized from `sz` alone. Entry bytes are checked against `sz` as they stream and fetching stops once the running length passes it; an entry listing more than 1,024 chunks is refused for its path before any of it is fetched.
- *Unknown data versions* leave their path unapplied with its previous base and stop the push: envelope headers of the blobs a path needs are checked when that path is fetched; an unknown version skips the path, the rest of the pull commits, and nothing is published this round.
- *Bounded work.* Local files are stat-skipped by recorded size and modification time, except that a file whose modification time is within two seconds of the last scan is always rehashed (racy timestamps; the apply guard hashes the file itself and never trusts the stat record). Only changed files are hashed, in chunks where the adapter streams; `Vault::read` remains whole-file — an accepted cost bounded by the 1 GiB per-file cap until a ranged read exists. Text is loaded only for paths both sides changed (the planner takes a text loader, §7.4 planner bullet as revised). The fold holds one running map per chain, one per head, and one per common ancestor — never one map per manifest; each round folds the stored graph (bounded by the prune below to the newest snapshot plus the deltas since it, at most the 100-delta snapshot trigger) with last-use eviction, and a blob leaves the cache when its path commits. Sealed manifests behind a snapshot that every head descends from are dropped from the local graph (a snapshot's pruned parents are satisfied by the snapshot itself); a missing or undecodable stored manifest is refetched by id, and a gap that cannot be refilled resets the cursor to `since=0` for a refold (base kept). State is saved per batch and skipped when nothing changed; the upload journal appends rather than rewriting whole; base copies are kept for notes only (only `.md` merges read a base text). A listing that errors aborts the round before anything is applied; a successfully empty listing is a legitimately empty vault, and its deletes flow through the normal merge (edit-beats-delete protects edited files). A read-only data-epoch device (§2) pulls and applies but never pushes. A `429` surfaces its `Retry-After` to the caller; the engine itself does not wait or poll.
- *Editor buffers* are the app's contract: paths with unsaved edits are flushed or handed to the round as dirty inputs before it starts (§7.6 safe apply); the engine sees files only.

**Change log and cursor.** The server assigns each committed blob (data or manifest) a per-vault sequence number, strictly increasing, gap-free *as presented to one vault* (a concurrent PUT may interleave; the log is the total delivery order clients receive blobs in). `GET /v1/vaults/{id}/changes?since={cursor}&limit=500` returns `{changes:[{seq,blob_id,size,kind}], next_cursor, has_more}`. The cursor is the last applied `seq` as a decimal string; clients treat it as opaque and store it verbatim. `since=0` replays from the beginning. **v1 servers do not prune the log** (§7.8): a year of reference activity is about 47,000 rows of ~120 bytes, and pruning is what strands a 90-day-old vault. The `410 resync_from_snapshot` contract is fixed now for when pruning ships at scale: the answer carries the newest snapshot manifest's `seq`, the server never prunes from that `seq` forward, a writer snapshots well inside the retained window, and on `410` the client **keeps its base** and replaces only its cursor — discarding the base would turn every later difference into a both-added conflict and resurrect deleted files.

**Where the merge base lives.** Per device, outside the synced folder, in app-data state (`delu-sync/<vault_id>/state.json`: cursor, head manifest id, reconstructed snapshot map, and the last-synced text of each note; plus the append-only upload journal and sealed-manifest store, 7.6). Native: the app-data/settings area beside `delu-sync.json`; web: OPFS. It is never synced and never inside the user's notes folder (about 20 MB for the reference library — the same job `.git` does for git sync). Base texts live on the device, so merges run offline and never depend on what the server still retains. If the state is lost, the device re-derives the snapshot map from the latest snapshot manifest plus a `since=0` fold and refetches base texts by blob id. **No base means keep both, never take one side.**

**No common ancestor** (two vaults started apart): the existing section 4 rule applies — merge as if both sides added every file, base empty. A lost base is not this case: the rule above keeps both versions instead.

### 7.5 Protocol

Base URL is the server the person typed or accepted (7.6); paths below are relative to it. All bodies are the envelope bytes for blob calls; JSON for control calls. Every error is `{"error":{"code":"…","message":"…"}}` with a machine code clients branch on and a sentence they may show. **Every call in v1 is authorised by the vault's authorising object before anything is read beyond routing or written at all** — including blob reads, which check the authoritative device record (no read cache, §7.8).

| Call | Auth | Meaning |
|---|---|---|
| `POST /v1/vaults` | Creator signature over the body; v1 creation gate (below) | Create a vault. Body: `{vault_id, ed_pub, x25519_pub, slot (opaque, ≤4 KiB), enrol_pub}`. Returns `201 {vault_id}`; `409 vault_exists` if the id is taken |
| `GET /v1/vaults/{id}/devices` | Enrolled device | List enrolled device fingerprints, scopes and public keys. (The server necessarily knows these; they are pseudonyms, 7.1) |
| `POST /v1/vaults/{id}/devices` | Enrolled device | Enrol a device directly (the pairing approval of 7.2 lands here server-side, after the server checks the approver's signature on the wrap) |
| `DELETE /v1/vaults/{id}/devices/{fingerprint}` | Enrolled device | Revoke a device (7.2). Takes effect at once for reads and writes |
| `GET /v1/vaults/{id}/slot` | None (public to `vault_id` holders, §7.1) | The recovery slot and `enrol_pub`. Useless without the recovery key |
| `GET /v1/vaults/{id}/recovery-challenge` / `POST /v1/vaults/{id}/devices/recovery` | Enrolment-key signature over the challenge (7.2) | Recovery enrolment with the recovery key (slice 3) |
| `POST /v1/vaults/{id}/pairings` | Enrolled device | Open a pairing session (7.2); returns `pairing_id` and expiry. The server stores no secret, code or hash for the session |
| `POST /v1/vaults/{id}/pairings/{pairing_id}/join` | None (sealed body, 7.2 step 2) | Submit the sealed join message `{sealed}`. The server stores opaque bytes until expiry |
| `GET /v1/vaults/{id}/pairings/{pairing_id}` | Enrolled device | Poll a session: the sealed join message (if any) and status |
| `POST /v1/vaults/{id}/pairings/{pairing_id}/approve` | Enrolled device | Approve with the sealed, signed wrap payload (7.2 step 4); enrols the pending device record carried in the signed payload. The server checks the approver signature before recording anything |
| `GET /v1/vaults/{id}/pairings/{pairing_id}/join-status` | None (payload is sealed to the joiner, 7.2 step 5) | Collect the sealed wrap payload once |
| `POST /v1/vaults/{id}/pairings/{pairing_id}/join-status/ack` | None (pairing_id is the capability, §7.2 step 5) | Acknowledge a collected approved wrap; deletes the session (`409 invalid_state` unless approved) |
| `POST /v1/vaults/{id}/pairings/{pairing_id}/hello` | Enrolled device | Store the approver hello once (manual entry, slice 3); `409 invalid_state` if one is already stored or the session left `waiting` |
| `GET /v1/vaults/{id}/pairings/{pairing_id}/hello` | None (per-pairing poll budget) | Fetch the approver hello (readable until a PAKE message arrives or expiry; reads do not consume it); `waiting` until stored, `410 gone` after expiry |
| `PUT /v1/vaults/{id}/blobs/{blob_id}` | Enrolled device | Store one envelope (≤ 2 MiB). **Authorise first, write second** (below). Create-only and idempotent: same id + same declared hash → `200`; existing id → `409 blob_conflict`; oversize → `413 too_large` |
| `GET /v1/vaults/{id}/blobs/{blob_id}` | Enrolled device | Fetch an envelope; `404 not_found`, `410 gone` after vault deletion begins |
| `GET /v1/vaults/{id}/changes?since=&limit=` | Enrolled device | The sequenced feed (7.4); `limit` ≤ 500 |
| `DELETE /v1/vaults/{id}` | Enrolled device | Delete the vault: soft-delete now, hard purge after a 7-day grace (exact table below) |
| `POST /v1/vaults/{id}/cancel-delete` | Enrolled device | Cancel a soft-delete within the grace (§7.5 deletion table); `409 invalid_state` when the vault is not deleting |
| `PATCH /v1/vaults/{id}` *(later, rotation)* | Enrolled device | Replace slot and `enrol_pub` at rotation; takes an expected epoch, `409` on a race (§7.2). Not in v1 |
| `DELETE …/blobs/{blob_id}` *(later, collection)* | Enrolled device | Client-driven garbage collection only (§7.4, deploy doc §9). Not in v1 |
| `GET /v1/vaults/{id}/nudge` (WebSocket) *(later)* | Signed upgrade (§7.8) | `{"changed":<seq>}` per commit. No socket in v1 (§7.8) |

In v1 every enrolled device is `admin`; the scope column exists in the device record for later finer scopes (§7.8) and no v1 call distinguishes them. Vault creation in v1 needs no sign-up machinery: the hosted Worker accepts creation only with the operator's shared creation secret, or not at all once the first vault exists (see deploy doc). Self-hosted servers configure the same gate, or none.

**Authentication without accounts: signed requests.** Headers on every authenticated call: `X-Delu-Device` (fingerprint: base64url of `SHA-256(ed_pub)[0..16]`), `X-Delu-Timestamp` (Unix ms), `X-Delu-Nonce` (16 random bytes, base64url), `X-Delu-Signature` (base64url Ed25519 over the canonical string below).

```text
delu-sync-v1\n<METHOD>\n<server-origin>\n<path including query string>\n<hex SHA-256(body)>\n<timestamp>\n<nonce>\n<fingerprint>
```

The server checks, in order: device enrolled and not revoked → **signature** (over the canonical string, which binds the server origin, the full path with query, and the body hash the client declared) → scope → timestamp within 5 minutes. Signature first, so an unsigned or badly signed request writes nothing anywhere, including any bookkeeping. Replay protection beyond the 5-minute window exists only for admin-class calls (enrol, revoke, delete vault), as a per-device counter the server stores; blob reads and writes are create-only or harmless to replay inside the window, and recording a nonce row per call to stop them costs more than it buys. Any failure is `401`/`403` with a specific code (`bad_signature`, `replay`, `revoked`, `wrong_scope`, `clock_skew`); clients never retry these except the one-retry `clock_skew` rule below. There are no cookies and no bearer tokens to steal from a server log or a browser profile: a leaked signature is worthless after five minutes and only for the exact call it signed.

**Slice-2 server freezes (`delu-sync-server`, handler core + in-memory store; conformance in `crates/delu-sync-server/tests/conformance.rs`).** JSON string fields carrying keys, the slot and signatures are base64url without padding. Creation gate: `Open | Closed | Secret`, the secret arriving as the `X-Delu-Creation-Secret` header (base64url, constant-time compare) and checked after the creator signature (the creator signs with the Ed25519 key named in the body, whose fingerprint the `X-Delu-Device` header must carry); `Closed` is the one-person default, and an empty configured secret is refused exactly like `Closed`, never as an open gate. Authorisation order per call is vault routing (unknown `404 vault_not_found`; soft-deleted `410 vault_deleting`; a deletion past its 7-day grace is purged lazily and then `404`) → enrolled/not-revoked (revoked keys are deleted but the fingerprint tombstone stays, answering `403 revoked`) → signature (`401 bad_signature`) → scope (`403 wrong_scope`; v1 records are all `admin`) → clock (`401 clock_skew`, error body carrying `server_time_ms`) → replay for admin-class calls (device enrol/revoke, pairing approve, vault delete/cancel-delete: the accepted nonce is recorded per device with its timestamp, records expire after twice the clock window, and a repeat inside the window answers `401 replay`) → rate limit (`429 rate_limited` + `Retry-After`, fixed per-minute windows counted only after authentication). Recovery challenges are stateless (verification N2): `GET …/recovery-challenge` returns `HMAC(challenge_secret, "delu-sync-recovery-challenge-v1" || vault_id || expires_at_ms)` with a 10-minute expiry and stores nothing, so unauthenticated GETs evict nothing; `POST …/devices/recovery` carries `expires_at_ms`, recomputes the challenge, verifies the structured enrolment signature (§7.2) over it, and consumes it in a used-set kept until expiry — junk attempts consume nothing, and there is no per-vault recovery counter in the core for a vault-id holder to exhaust (throttling unauthenticated callers is the adapter's per-source job); failures answer `401 bad_signature` or `401 challenge_expired`. Pairing approve carries only `{sealed_wrap}`: the server verifies the approver signature over the extended wrap (§7.3) with the caller's enrolled key and enrols the pending device record the signature covers; a forged wrap answers `403 bad_signature` and enrols nobody, while re-approving the identical record answers `200` again and a wrap for a different joiner in an approved session answers `409 invalid_state`. Join is accepted once per session (`429 rate_limited` on a second join, `413 too_large` over 1 KiB of sealed bytes); expired sessions answer `410 gone` once and are then deleted, except an approved wrap, which lives 24 hours, survives repeated reads, and is deleted when the joiner acknowledges (`POST …/join-status/ack`) or expires. Unauthenticated join-status polls are counted per pairing session after lookup, never against a vault budget. Blob PUT answers `201` on first store and `200` on an idempotent re-PUT of identical bytes (sequenced once per id), `409 blob_conflict` on different bytes, `413 too_large` over 2 MiB for data kind bytes or 16 MiB for manifest kind bytes (the server is a dumb store: it sizes by kind byte and does not interpret envelopes). Adapters purge elapsed deletions by calling `purge_if_due`, so purge does not depend on a later client call. Changes: `since` defaults to `0`, `limit` defaults to and clamps at 500, malformed cursor/limit answers `400 bad_request`; `next_cursor` is the last returned `seq` as a decimal string. Codes added by this slice beyond the list above: `bad_request` (400), `vault_not_found` (404), `device_exists` (409), `invalid_state` (409), `challenge_expired` (401), `internal_error` (500); unmatched method+path combinations, including the Later PATCH, blob-DELETE and nudge rows, answer `404 not_found` in v1.

**Slice-3 server additions (manual pairing over HTTP).** `POST …/pairings/{id}/join` also accepts `{pake_msg_a}` before the sealed join: the session moves `waiting → pake-started → joined`, the approver polls the initiator message from `GET …/pairings/{id}` (`pake_msg_a` field), and each of `pake_msg_a`/`sealed` is accepted once (a repeat answers `429 rate_limited`). The approver hello is stored once and readable until a PAKE message arrives or the session expires (reads do not consume it); hello and join-status fetches count per pairing session after lookup, never against a vault budget. Everything else in the slice-2 freeze paragraph stands.

**Wrong clocks.** A timestamp more than 5 minutes from server time fails `401` with code `clock_skew` and the server time in the error body. The client computes its offset, re-signs the same call once with the corrected timestamp, and retries that one call; if it still fails, it shows one plain sentence ("This device's clock looks wrong. Check the date and time, then sync again.") instead of looping.

**Blob PUT: authorise first, write second.** The vault object verifies the signature over the client-declared body hash, checks scope and rate limits, and only then writes — with a conditional put (`onlyIf` etag-does-not-match `*`) carrying the declared hash as the storage `sha256` option, so the store itself rejects both an existing key and a body that does not match the hash that was authorised. Bytes never land before authorisation; a removed device that still knows blob ids can overwrite nothing. An existing id with the same declared hash answers `200` (the bytes are already there, by hash equality at the store); an existing id with a different hash answers `409 blob_conflict`.

**Browser requirements (the web build is wasm).** The client path is one Rust code path over the existing `HttpClient` port (`crates/delu-ports/src/http.rs`: `reqwest` native, `fetch` in the browser) — no raw sockets anywhere. Consequences the protocol is designed around: no custom header is a problem (`fetch` sets them fine); file downloads arrive whole-body in `HttpResponse.body` and uploads go whole-body in `HttpRequest.body`, so the 1 MiB chunk cap (7.4) also bounds client memory; CORS is the server's job — the reference server answers preflights and allows any origin with explicit allowlist configuration on self-hosted instances, because authentication is by signature, not cookies, so `Access-Control-Allow-Origin: *` carries no ambient authority. A self-hosted operator who prefers an origin allowlist sets one in config; the protocol does not depend on it. HTTPS is required except for loopback (a browser refuses mixed content and signed requests over plain HTTP to a public host are pointless anyway).

**Cursor, conflicts, retries.** Upload order inside a round: data blobs first (any order, resumable), manifest last (the commit). Re-running a round is safe because of §7.3's seal-once rule: the sealed manifest bytes are resent, data blobs already acknowledged are recorded by `(path, plaintext hash, blob_id)`, and an unacknowledged data blob is retried under a new id — a `409` on a data blob means "pick a new id", never "retry the same bytes". A repeated manifest commit is a no-op the server sequences once per distinct id. A client that crashes after uploading blobs but before the manifest leaves orphans, which later client-driven collection reclaims (deploy doc §9) — never incorrectness. Two clients racing manifests produce the fork of 7.4, resolved by graph merge on the next sync of either; the server never rejects a manifest for concurrency reasons.

Retry rules (client): retry only transport failures, `429`, `5xx`, and the single `clock_skew` re-sign above, with exponential backoff 1 s → 60 s cap, jitter from caller-supplied entropy, honouring `Retry-After` when present; stop immediately on other `401`/`403`/`409`/`413` errors and surface the plain sentence. Backoff runs on the platform's timer adapter; while the app is at rest nothing retries (Article 2 — a failed sync waits for the next trigger, 7.6).

**Rate limits** (hosted defaults; self-hosted servers configure the same knobs — deploy doc §6). Quotas and creation throttles beyond the v1 creation gate are later (§7.8); the limits below are the abuse floor that ships:

| Limit | Hosted default | Code when hit |
|---|---|---|
| Vault creation | Closed after the first vault, or the operator's shared creation secret (v1 gate above) | `403 creation_closed` |
| PUT rate | 120/min per vault | `429 rate_limited` + `Retry-After` |
| GET blob rate | 600/min per vault | `429 rate_limited` |
| Changes poll | 60/min per vault (rounds pull on triggers, §7.6, so this rarely binds) | `429 rate_limited` |
| Pairing session | 10-minute expiry; join message accepted once per session | `429 rate_limited` / `410 gone` after expiry |
| Recovery enrolment | Adapter per-source throttle (core: none; stateless challenges, verification N2) | `429 rate_limited` |
| Single envelope | 2 MiB (data); 16 MiB (manifest — only snapshot manifests approach it; see 7.4) | `413 too_large` |

These numbers are the abuse floor, not product limits, and they do bind one real moment: **first sync**. A 2,000-note vault uploads ~2,000 data PUTs; at 120/min that is about 17 minutes of PUTs before any backoff (§7.6 states the same number where the person sees it). Steady state is far under the ceiling: the reference vault uses roughly 3,900 PUTs a month (deploy doc §2). A hosted storage quota (256 MiB derived in deploy doc §11) joins these limits when quotas ship (§7.8); in v1 the bound on a vault is the account's own storage, and creation is the gate.

**Deletion, exactly.**

| Action | What is deleted | When | Undo |
|---|---|---|---|
| Revoke a device | The device's public keys and scope | Immediately, reads and writes | Re-pair the device (7.2) |
| Delete the vault | Everything: device records, slot and `enrol_pub`, change log, every envelope | Soft-delete immediately (all calls `410 vault_deleting` except a signed cancel), hard purge — blob objects and database rows physically removed — 7 days later, driven by a server alarm/sweep | Within the grace: an enrolled device can cancel. After purge: never, by anyone, including the operator's own tools (backups, when they ship, exclude deleted vaults within one backup cycle) |

Deletion by a malicious or compromised server cannot be forced; the guarantee is: an honest server purges on this schedule, and the client copy (7.7) never says more than that.

**Do not double up:** if the app detects another sync working on the same folder (built-in git sync on, or Syncthing/Dropbox conflict copies appearing — `detect_conflict_copy`, section 4), Settings and the status line warn and offer to pause Delu Sync for that folder (7.6). Two engines writing one folder is how notes get hurt; the warning is a feature, not a nag.

### 7.6 Client in the app
One Rust client path on desktop, Android and web, per the brief: merge planning is pure (`delu-sync` manifest fold and path planner + sections 3–4 merges, `delu-crypt` envelopes), IO goes through existing ports (`Vault`, `HttpClient`, `SecretStore`, `Clock`, `IdGen`, plus the new `RandomSource`, a signer port for the web build's WebCrypto adapter (§7.6 web build), and a `SyncStateStore` port for the §7.4 state — native adapter: app-data files; web adapter: OPFS). The app glue is a new module beside the git sync UI (`apps/delu-pad/src/delu_sync/`), reusing its `Status` line, conflict banner and merge view verbatim: a Delu Sync conflict is the same `Item`/`MergeOutcome` shape, so the person sees one sync story, not two.

**Where it plugs in.**

- Settings › Sync gains a **Delu Sync** block under the built-in git block: server address (empty = the hosted default once the owner names one; any self-hosted URL works, exactly like a git remote), **Turn on Delu Sync** (consent sheet, 7.7), **Add a device**, **Remove a device…**, **Delete vault on server…**, and the same device-name field git sync has. Vault key material is never shown. At creation the screen shows the recovery key once (§7.2) and asks for confirmation that it was kept; at recovery the person types or pastes it. There is no rotation screen in v1 (§7.8).
- Status line: the existing sync status (`off · waiting · syncing… · synced {ago} · {n} to look at`, `apps/delu-pad/src/delu_sync/model.rs`) is shared; Delu Sync adds only its own failure sentences ("Delu Sync couldn't reach {host}", "this device was removed from the vault", "update this device to keep syncing").
- Conflict banner and merge view: unchanged. Callouts, conflict copies and the keep-this/keep-other/keep-both choices are the same objects git sync produces (§§3–5).

**When it runs (power budget, Constitution Article 2 — no polling at rest, no socket in v1).** Sync rounds start on: app start, window focus returning, local edits settling (the same 120-second debounce shape as git's `CommitDebounce` — one scheduled wake-up, nothing before it), **the app going to the background** (window focus lost, browser `visibilitychange` to hidden, Android `onStop`: flush pending changes at once; one WorkManager job on Android carries what does not finish — a 120-second timer alone never fires on a frozen phone, and pocketing the phone 30 seconds after an edit must not strand it), app quit with pending changes, manual **Sync now**, and the browser `online` event. There is no timer while idle and no heartbeat. Automatic rounds respect the reader's battery gates where the platform reports them (on battery / low-power: defer except on background flush, quit and manual — a Settings row, default defer). A round is: pull (changes → blobs → manifest graph fold → three-way apply) then push (snapshot diff → blob uploads → sealed manifest commit), the same order as git sync's commit/pull/push (§5), and it never blocks typing: file IO and network run off the UI path, long vaults are sliced with a budget, progress text changes at most once a second.

**Safe apply (the §5 rule, carried into §7).** Pulling never overwrites typing. At plan time the round records the hash of every local file it read; before replacing a file it hashes the file again — if it changed since the plan, the path is skipped and left dirty for the next round. Writes go through `.delu-tmp-*` and rename, now a `Vault` conditional-write shape (hash-then-rename), not a bare overwrite: `write_if_unchanged` and its delete counterpart `remove_if_unchanged` are port methods (default implementation re-reads, hashes and writes; the native and OPFS adapters override with an atomic temp-file-plus-rename under the editor lock, so check and write are one step). Before overwriting or deleting, the engine calls the history hook (`before_overwrite`/`before_remove`, returning `Result` — the app wires it to `delu-doc` versions with the another-device force flag); the hook runs only after the hash guard passes, and a hook error skips the path dirty, untouched. For a note open in the editor, the merged text takes the same external-change path the watcher uses (§6), so the editor buffer and the file cannot silently disagree. The typing-during-a-round case is a named test of the client slice.

**Offline queue.** Pending work is a journal (`SyncStateStore`, append-only, fsynced before the round is considered started): changed paths noticed since the last synced snapshot, in order. Offline edits coalesce by path (latest content wins; the journal records the path and its current hash, not copies of text). On reconnect the round replays under §7.3's seal-once rule: the sealed manifest bytes are resent as they are, acknowledged data blobs are skipped by `(path, plaintext hash, blob_id)`, and a `409` on a data blob picks a new id. A journal and sealed-manifest store that survive a crash are the reason a kill during first sync resumes instead of restarting.

**First sync of a large vault.** Creation uploads everything not already superseded — for the reference 2,000-note/20 MB library, ~2,000 small PUTs. At the 120/min PUT rate limit (§7.5) that is **about 17 minutes of uploads before any backoff**, however fast the link is; the progress line says so plainly ("Syncing… 1,240 of 2,000 files", the same vocabulary as the embedding download, cancellable, journal-resumed across restarts). Joining an existing vault downloads the same way, bounded by the GET rate. Nothing is ever deleted locally by a first sync: the base starts empty, so local files and remote files merge under the both-added rule (§7.4) and conflicts keep both copies.

**The web build.** This is the web build's sync story (git has no CORS story there, §3.3 of the brief): OPFS vault ⇄ Delu Sync, one code path, `fetch` adapter, chunk cap bounds memory. Device identity is persistent, not per-tab: the web device's Ed25519 and X25519 keys are generated as **non-extractable WebCrypto keys** held in IndexedDB, with `VK` wrapped to them there, behind the signer port (a WebCrypto adapter is input translation, so the shared-code rule holds). A reload keeps the same device identity: no unlock prompt, no fresh enrolment per reload, no recovery-rate-limit burns while testing. Recovery (slice 3) lands before the web slice precisely so no web flow depends on a slot that does not exist yet. One honest limit stays, surfaced in copy (§7.7): the host serving the tab serves the wasm, and a hostile host can read that tab's `VK` from memory (§7.1) — native enrolment is the root of trust. Safari may also evict OPFS storage, so the web build treats the server copy as durable and re-downloads on an empty vault without drama (empty base, pull everything).

**Pairing UI.** QR display is drawn by the app (a small encoder crate is a slice decision; licences must pass `deny.toml`) and carries the pairing secret screen-to-camera (§7.2); QR *scanning* uses the platform camera where one is already plumbed (Android first, browser `getUserMedia` second) and manual PAKE entry everywhere (§7.2 step 6). The approval sheet is a blocking step with the new device's name and key fingerprint — it is the human half of the security model, so it gets the consent sheet's prominence, not a toast.

### 7.7 Privacy copy (exact wording drafts)

Voice: the existing consent-sheet voice — named host, named data, one decision, remembered per library. Final text is the owner's, but these drafts are the spec's commitment to what will be said; code copy defaults to them.

**Turning it on (consent sheet, before the first upload):**

> **Delu Sync**
> Delu Sync keeps an encrypted copy of this folder on {host}. Your notes are encrypted on this device first. The server gets scrambled blobs with random names — never your file names or your words. It can see blob sizes, times, and how many changes you make.
> Delu Sync creates a recovery key for this folder and shows it once. Keep it somewhere safe: if you lose every device and the recovery key, the cloud copy can't be opened again. Your files on this device are not affected.
> {host} is {Delu's hosted server / a server you chose}. Nothing is uploaded until you turn this on.
> [Turn on Delu Sync] [Not now]

**What's stored (Settings › Sync › Delu Sync, always visible while on):**

> On {host}: encrypted note blobs and a change list (random ids, sizes, times), this vault's device public keys, and the recovery slot (scrambled, useless without your recovery key). Not stored: file names, note text, your email — there is no account.
> Your server, your limits. [Delete vault on server…]

**Removing a device:**

> {device} can no longer sync, starting now. It keeps whatever it already downloaded — removing it can't reach into a device you don't have, and it can still read copies it already has. It cannot re-join by recovery: that needs your recovery key, which devices never store. Keep that key like a vault key. [Remove device] [Cancel]

**Deleting the vault:**

> This permanently deletes the encrypted copy on {host}: every blob, the change list, and the device keys. The server purges it within 7 days; you can cancel any time before the purge. After that it cannot be undone or recovered — by us either.
> Files on this device are not deleted.
> Type DELETE to begin. [Delete vault] [Cancel]

**Costs:** the hosted service (the owner's own Cloudflare account; a hosted offer to other people is a later decision — deploy doc §11) is free to the person turning it on. Self-hosting costs whatever the person's server costs. If hosted terms ever change, this block changes in the same release, before anything new applies to anyone.
**Web build:** in a browser vault the Settings block adds one sentence: "The site serving Delu can read this vault while the tab runs. Enrol this browser from a device you trust." (§7.1)

**Network listing:** before any shipped build names a hosted sync host, it gets a row in `docs/architecture/network.md` and `cicd/network-allowlist.txt` with the owner's sign-off (Constitution Article 6). A user-typed self-hosted URL needs no row, exactly as user-typed git remotes don't.

### 7.8 Boundaries

Delu Sync never merges on the server, never names a file server-side, and never asks for an account.

**Later (designed or noted now, not in v1; each needs its own spec revision, not a silent extension):** model C, the encrypted operation log with live co-editing (it reuses this section's pairing, envelopes and server); the nudge WebSocket and hibernation; key-rotation screens and flows (the epoch, key chain, roster and expected-epoch `PATCH` are already fixed in §7.2/§7.5 so it can ship without breaking joined or recovered devices); finer device scopes (the field stays, everyone is `admin` in v1); sign-up gating, per-IP limits, storage quotas and spending limits beyond the v1 creation gate (the 256 MiB hosted figure is derived in deploy doc §11 and kept there); the server read cache; change-log pruning (the `410` contract is fixed in §7.4); client-driven garbage collection beyond the rules in §7.4/deploy doc §9 (at reference activity history grows about 2 MiB a day, so a bounded vault needs it within months at scale — not for one person on a free account); nightly backups and restore drills (each device holds the whole library in plaintext; the server copy is the spare); self-host *packaging* (Docker image, Caddy example, systemd unit — the shared server core and its adapters stay); a hosted hostname (until the hosted-beta slice names one; a typed server URL needs no network row); blob packing (many small notes per PUT — the cost lever in deploy doc §4), resumable chunk uploads, and manifest sharding past ~20,000 files.
**Full history sync (later; version history stays local per device in v1):** syncing each device's local version history (`.delu/library/history/`, §1 "Never" for v1) so any device can restore any version. It would need: per-device version names carried in the encrypted manifest (a device-scoped namespace, so two devices' versions of one note never collide), pruning rules that do not fight across devices (each device prunes only its own versions, against a shared budget, never another device's), and a per-vault budget for stored history blobs (count/bytes, with the padded-envelope cost counted). The envelope kind registry (§7.3) and the manifest entry format (§7.4: chunk list, total size, content hash per entry) must stay open to it — new kinds/fields added by registry extension, unknown-version push-stop (§7.3) still applying — so slice 1 deletes nothing this needs.

**Must stay in v1** (the review's cut list, kept): authenticated pairing with the QR secret and signed wraps (§7.2); the envelope format as specified (§7.3); the recovery key, required (§7.2); the graph merge rule, manifest content hashes and the safe write (§§7.4, 7.6); the local base store (§7.4); seal-once with the never-reuse-a-nonce rule (§7.3); authorise-then-write with conditional puts (§7.5); version handling for mixed app versions (§§7.3, 7.4); no timer at rest, with the flush on background (§7.6); two-device convergence tests against the in-memory server (deploy doc §8).

What ships first is §10's slices in the deploy doc, in order, each with its acceptance tests.

## 8. Rules for anyone writing another client

1. Never rewrite a note you were not asked to edit. Change only the bytes of the block that changed.
2. Never delete a line from an annotation log. Append events; merge by union.
3. Never write conflict markers into a note. Use the callout and a conflict copy.
4. When in doubt keep both.
