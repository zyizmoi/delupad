# Sync protocol: the on-disk contract

Everything Delu Pad syncs is a plain file. Any tool that copies files between devices (Syncthing, iCloud, Dropbox, OneDrive, git you run yourself) works, and none needs a Delu account. This document is the contract that makes that safe: what the files are, what may be copied, and how two diverged copies are put back together. The built-in git sync and the later Delu Sync server follow the same rules, so a note ends up the same whichever way it travels.

Status: sections 1 to 6 describe code that exists and is tested (`delu-sync`, `delu-annot`, `delu-git`, `delu-native`). Section 7 specifies Delu Sync (not yet built); hosting, costs and the phased plan are in [specs/delu-sync-deploy.md](specs/delu-sync-deploy.md).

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

## 7. Delu Sync (specified, not yet built)

Optional end-to-end encrypted sync. It carries the same files with the same merge rules (sections 1 to 6); the merge happens on the devices, never on the server. The server is a deliberately dumb store: encrypted blobs in, sequenced change list out. Anyone can write one (the protocol below is the whole contract), and the reference server is MIT and self-hostable. Hosting the reference implementation — Cloudflare Workers + Durable Objects + R2, the self-hosted Rust binary, costs at 1k/10k/100k vaults, and the phased plan — is [specs/delu-sync-deploy.md](specs/delu-sync-deploy.md).

Decisions here that refine the BRIEF §4.4 draft, stated once:

- Blob endpoints are vault-scoped (`/v1/vaults/{vault_id}/blobs/{blob_id}`), not the draft's flat `/v1/blobs/{id}`: the server must route to one vault (for ordering and auth) before it can store anything.
- The vault key is a random 256-bit key, not derived directly from the passphrase. The passphrase derives a *wrapping* key (Argon2id) that unwraps the vault key from a small stored slot. Lose the passphrase and every enrolled device, and the cloud copy cannot be opened again; local files are unaffected. Random-key-plus-wrap is what makes key rotation and device removal possible without re-encrypting every blob (section 7.2).
- The draft's "vault manifest (path to blob id)" open question is settled in section 7.4: immutable, encrypted, delta manifests folded in server-sequence order, merged three-way on the devices.

### 7.1 Threat model

| Actor | What we assume | What stops them |
|---|---|---|
| Server operator, honest-but-curious or later compromised | Sees every stored byte, every request, every timestamp; may keep the data after deletion requests | End-to-end encryption (7.3): no file names, no text, no manifest readable server-side. Deletion is best-effort against a malicious operator (7.5) and the copy says so |
| Network attacker | Reads, replays, injects, delays traffic | TLS everywhere, plus signed requests (7.5) and AEAD (7.3): a replayed or transplanted blob fails authentication |
| Another vault's user, or anyone who learns a `vault_id` | Knows the vault exists and its id | `vault_id` alone authorises nothing; every call needs a signature from an enrolled device key |
| A removed or lost device | Still holds the vault key and any ciphertext it already downloaded | Revocation stops new server access at once (writes) or within 60 s (blob reads, 7.5). Key rotation (7.2) protects blobs written after rotation — and nothing can protect ciphertext already copied: the copy in 7.7 says this plainly |
| Offline brute-forcer with a leaked server copy | Has the passphrase slot and unlimited tries | Argon2id cost (7.3) plus a random vault key: cracking the slot means cracking the passphrase at Argon2id prices, once per guess |
| Traffic analyst (the server, or anyone who can see the connection) | Sizes, timing, counts, client IP | Limited, not eliminated (table below): padding, fixed-size chunks and edit batching shrink what leaks; IP addresses and online timing cannot be hidden from the server being used |

**Guaranteed:** file contents and file names stay confidential and tamper-evident against everyone except a device enrolled in the vault; a server that rolls history back, reorders it, or swaps blobs is *detected* by an up-to-date device (manifest parent chain + locally pinned head, 7.4) — detection, not prevention: a malicious server can withhold or delete data, and a fresh device joining through it receives the history it is shown (the pairing fingerprint check, 7.2, is the out-of-band anchor).

**Not promised:** protection against a compromised device or operating system; anonymity against the server operator; availability against a server that refuses to serve.

**What the server still sees, and the limits we put on each:**

| Metadata | How much it leaks | Limit |
|---|---|---|
| Blob sizes | Exact length, if unpadded | Plaintext padded to a multiple of 16 KiB (7.3); large files in fixed 1 MiB chunks, so size is known to the nearest chunk plus a padded tail |
| Times and counts | When syncs happen, how many blobs per sync, manifest frequency | Client batching: uploads happen on the existing 2-minute edit debounce, on quit, on foreground and on nudge — never per keystroke (7.6). Sync frequency still correlates with writing hours; accepted |
| `vault_id`, device public keys and fingerprints, device count | A stable pseudonym linking one vault's devices and requests together | Accepted: routing and auth need a vault id. Public keys are not user identities — no email, no account, nothing to join up with any other service |
| Manifest vs data blob | One bit per blob, from the authenticated envelope header (7.3) | Accepted: the change feed must tell clients which blobs are manifests. Nothing else about a blob's role is visible |
| Client IP addresses and WebSocket online times | The server sees who connects and when | Accepted and stated in the copy (7.7). The nudge socket is optional and off while the app is in the background (7.6) |
| Approximate vault size and file count | Sum of blob sizes; manifest sizes track file count | Padding bounds the per-file leak, not the total. A user who needs this hidden needs a different tool; the copy (7.7) lists sizes and times as visible |

Server logs: the reference server logs no blob ids, no vault ids beyond what routing needs in memory, no IP addresses beyond a short-lived abuse counter (hashed, rotated daily), and no request bodies — ever. Operators of self-hosted servers choose their own logging; the reference binary's defaults are the spec (deploy doc §9).

### 7.2 Keys, pairing, rotation

Three kinds of key, three lifetimes:

| Key | What it is | Lives where | Lifetime |
|---|---|---|---|
| Device signing key (Ed25519) | Signs every request; identifies the device to the server | `SecretStore` (OS keychain native; session store on web until the encrypted browser store lands) | Until the device is removed or reset |
| Device wrap key (X25519) | Receives the vault key during pairing, encrypted to it | Same slot | Same |
| Vault key `VK` (256-bit random) | Encrypts every blob and manifest (via HKDF, 7.3) | Wrapped copies only: per-device (in `SecretStore`), per-passphrase (the slot), per-device at rotation. Never on the server in the clear | One *key epoch*; rotation replaces it |

Device private keys never leave the device. The server stores public keys and scopes (`read`, `write`, `admin`); a server breach leaks no usable credential, because requests are signed, not bearer tokens (7.5).

**Creating a vault (first device).** The device generates `VK`, its two key pairs, and — when the person sets a passphrase — an Argon2id slot: an XChaCha20-Poly1305 envelope of `VK` under `HKDF(Argon2id(passphrase, salt), "delu-sync-slot-v1")`, with the KDF parameters and salt stored alongside (at most 4 KiB total). The server stores this slot as opaque bytes, and also stores the *enrolment verifier key* `EVK = HMAC-SHA256(VK, "delu-enrol-v1")` — 32 bytes that look random, are useless for decrypting anything, and cannot be brute-forced back to `VK`. A passphrase-recovery enrolment proves knowledge of `VK` by answering a server-issued single-use challenge with `HMAC-SHA256(EVK, challenge || new-public-keys)`: only a client that unwrapped the true `VK` can compute `EVK`, and the server verifies with the stored `EVK` without ever holding `VK`.

**Pairing a new device (an enrolled device present).** No account, no email; the server never sees `VK` or the pairing code.

1. Existing device: **Settings › Sync › Add a device** creates a pairing session on the server (signed request): a random 128-bit `pairing_id` and a one-time 8-character code (40 bits, grouped `XXXX-XXXX`), of which the server stores only its SHA-256. The session expires in 10 minutes and allows 5 code attempts. The screen shows the code and a QR (`delu-sync://pair?u=…&v=…&p=…&c=…`) carrying server URL, `vault_id`, `pairing_id` and code. Manual entry of those fields works on every platform; scanning the QR is platform glue (7.6) and never the only path.
2. New device generates its key pairs and an ephemeral X25519 pair, then joins: `POST …/pairings/{id}/join {code, ed_pub, x25519_pub}`. The server checks the code hash and attempt count and stores the pending public keys. Nothing about the vault is revealed to the joiner yet.
3. Existing device polls the session (signed), sees the pending keys and a short compare-code: Crockford base32 of the first 5 bytes of `SHA-256(ed_pub || x25519_pub)`, grouped (for example `7K2Q-9M4`). The new device shows the same code. The person checks they match, then approves — this is the step that stops a malicious server substituting its own keys, and the UI must not let it be skipped or buried.
4. Approval (signed, `admin` or the enrolling device — see scopes in 7.5) carries a wrap payload: `XChaCha20-Poly1305` of `(VK || key_epoch)` under a key from HKDF over X25519(ephemeral, new device's X25519 public key). The server promotes the pending keys to a device record (default scope `write`; `admin` is a separate, explicit choice on the approving screen) and deletes the session and, after delivery or 24 hours, the wrap payload.
5. The new device polls its join status signed with its new (not yet authorised) signing key — the server accepts this self-signature for this endpoint only, checking the key matches the pending record — receives the wrap payload, and unwraps `VK`. The server learns: a device joined, when, and its public keys. Nothing else.

**Joining without any enrolled device (passphrase recovery).** Slice 3 of the plan (deploy doc §10); specified here so the slot is designed once. The new device fetches the slot, derives the wrapping key from the passphrase the person types, and unwraps `VK` — a wrong passphrase fails AEAD authentication, indistinguishable from a damaged slot. It then enrols with the EVK challenge proof above. Recovery enrolments are rate-limited hardest of all (7.5): this endpoint is where an attacker guesses passphrases online.

**Removing a device.** An `admin` device signs a revoke; the server deletes the public keys at once. Writes stop immediately; blob reads stop within the 60-second authorisation cache (7.5). The removed device keeps its copy of `VK` — revocation is a locked door, not an amnesia potion, and the Settings copy says so (7.7). If removal follows a loss or theft, rotate:

**Key rotation.** An `admin` device generates a new `VK` (epoch + 1), writes a wrap payload for every remaining device (same X25519 wrap as pairing), replaces the slot and `EVK` (re-wrapping under the passphrase it asks the person to re-enter, or dropping passphrase recovery until someone re-sets it), and announces the new epoch in the next manifest. From then on, new blobs use the new key; old blobs stay under the old key (the envelope header carries the epoch) and are re-encrypted only when next edited. A removed device holding the old `VK` can still read old ciphertext it copied — rotation protects the future, and 7.7 says exactly that. Full re-encryption sweeps are a non-goal: they cost server, bandwidth and battery to defend blobs the removed device may already hold in plaintext-adjacent form.

**What the vault key never does:** it is never derived from the passphrase alone (a weak passphrase would make every leaked blob an offline cracking oracle at zero marginal cost per guess beyond the KDF), never sent to the server, and never stored unwrapped outside `SecretStore` and process memory.

### 7.3 Crypto envelope and crates

Every stored object (data blob or manifest) is one encrypted envelope:

```text
header (27 bytes, plaintext)        ciphertext
┌─────────────────────────────┐     ┌──────────────────────────────────┐
| version u8 | kind u8 | epoch u16 BE | nonce 24 B | XChaCha20-Poly1305 │
└─────────────────────────────┘     └──────────────────────────────────┘
kind: 1 = data blob, 2 = manifest
```

- Plaintext (before encryption): `original_length u64 LE || content || zero padding to a multiple of 16 KiB`. Manifests pad the same way. Padding hides the exact length of small files inside a 16 KiB bucket; it does not hide that a 1 MiB chunk is full.
- Key: `HKDF-SHA256(VK, info = "delu-sync-blob-v1" || key_epoch)` — one subkey per epoch. The 24-byte nonce is random per envelope, so nonce reuse needs a birthday collision in 2^96.
- AAD: `"delu-sync-blob-v1" || vault_id(16 B) || blob_id(16 B) || header[0..4]`. A blob transplanted to another vault or id, relabelled as a manifest, or moved across epochs fails authentication.
- Integrity of the *set* (which envelopes belong to history) is the manifest parent chain (7.4), not the envelope alone.

| Primitive | Crate | Licence | Wasm |
|---|---|---|---|
| XChaCha20-Poly1305 | `chacha20poly1305` 0.11 (`default-features = false`, `alloc`) — already in the tree (`crates/delu-native/src/file_secrets.rs`) | MIT or Apache-2.0 | Pure Rust, `no_std`+alloc |
| Argon2id (passphrase slot; OWASP floor 19 MiB, 2 passes, 1 lane — the same `KdfParams` the encrypted file store already uses) | `argon2` 0.6 (`default-features = false`, `alloc`) — already in the tree | MIT or Apache-2.0 | Pure Rust; salt bytes are supplied by the caller, so no getrandom feature is needed |
| HKDF-SHA256, HMAC-SHA256, SHA-256 | `hkdf` 0.13, `hmac` 0.13, `sha2` (workspace dep) | MIT or Apache-2.0 | Pure Rust |
| Ed25519 signing (device identity, request signatures) | `ed25519-dalek` 2.x | BSD-3-Clause | Pure Rust |
| X25519 (pairing and rotation wraps) | `x25519-dalek` 2.x | BSD-3-Clause | Pure Rust |
| Random bytes, ids | A new `RandomSource` port in `delu-ports` (`fill(&mut [u8])`); adapters use the OS RNG native and WebCrypto on web. Core code takes bytes as inputs, per the workspace rule — no `getrandom` call inside a core crate | — | — |

All licences are already `allow`ed in `deny.toml` (MIT, Apache-2.0, BSD-3-Clause); `cargo deny check bans licenses sources` and the wasm size guardrail (`cargo xtask core-wasm build`, Constitution Article 1) are acceptance gates for the slice that adds them — byte cost is measured then, not guessed here. No crate with a build script, C dependency or `unsafe` beyond what the tree already carries is needed. Ring/rustls TLS stays in the platform HTTP adapters (the `delu-llm` precedent), never in the new core crate.

New core crate: **`delu-crypt`** (envelope, slot, pairing wraps, signature canonicalisation; pure functions over caller-supplied bytes and keys, `wasm32-unknown-unknown` clean, forbid-unsafe, thiserror error type, test vectors committed). Manifest planning and merging live in `delu-sync` beside the existing merge rules (7.4).

### 7.4 Data model: blobs, chunks, manifests, change log

**Blob ids** are 128 bits of randomness, Crockford-base32 encoded (26 characters), never ULIDs: a ULID's timestamp bits would hand the creation time to anyone who sees an id in a log. Ids are unguessable and carry no meaning; `vault_id` is the same 128-bit form. Collision handling is defined at PUT (7.5), not by hope.

**Whole file or chunks.** Two sizes, one rule:

| File | Stored as |
|---|---|
| ≤ 1 MiB (notes, annotation logs, `format.json`, most attachments) | One whole-file blob. A note is one blob, so a peer fetches a note in one request and the three-way merge (section 3) runs on the decrypted text |
| > 1 MiB | Fixed 1 MiB chunks, each its own blob, listed in order in the manifest entry. No deduplication in v1 (random ids + random nonces make equal plaintext chunks unequal ciphertext; the cost is stated in the deploy doc) |

Fixed chunks beat content-defined chunking here: notes are small, large files are mostly images/PDFs that change wholesale, and fixed chunks need no rolling-hash code in the core. A 1 MiB cap also keeps every PUT far inside every hosting limit (Cloudflare's 100 MB request-body ceiling, the 128 MB Worker memory ceiling, the `HttpClient` port's whole-body buffering — see 7.6) with room to spare. Maximum file size in v1: 1 GiB (1,024 chunk PUTs). The manifest entry records chunk ids, count and total plaintext size.

**Manifests.** The manifest is the only mutable-looking thing in the system, implemented as immutable blobs plus a chain:

```json
{"v":1,"parents":["<manifest_id>"],"key_epoch":1,"at":<client ms>,
 "device":"<fingerprint>","upserts":{"Essays/Plan.md":{"b":["<blob_id>"],"sz":8123}},
 "deletes":[],"snapshot":false}
```

- A manifest is a **delta** against its `parents` (the head manifest(s) the writer had applied): `upserts` and `deletes` transform the parent snapshot into the writer's snapshot. Reconstruction folds first-parent chains; a *snapshot* manifest (`snapshot:true`, full `files` map instead of `upserts`) resets the chain. A writer emits a snapshot when the delta chain exceeds 100 manifests or the reconstructed snapshot would exceed 8 MiB (the manifest envelope cap is 16 MiB, 7.5; a vault whose full snapshot alone exceeds that needs manifest sharding — a stated later revision, 7.8, triggered at roughly 20,000 files).
- **The server never interprets a manifest.** The change feed (7.5) lists new blob ids in sequence order with their envelope `kind`; clients fetch manifest blobs, decrypt them, and fold them in sequence order. The manifest PUT is the commit point of a sync round: data blobs uploaded before it are inert orphans until a manifest references them, so a crash mid-upload publishes nothing.
- **Applying a remote manifest** is a three-way snapshot merge, using this device's last-synced snapshot as the base and the section 4 rules per path: rebuild `base`, `ours` (local files), `theirs` (folded remote snapshot); for each path, changed-on-one-side takes that side, both-changed with different blobs goes through the content merge for its class — `.md`: `merge_markdown(base, ours, theirs)`; `.jsonl` logs: lossless union; `format.json`: epoch max; anything else: keep both (conflict copy). Deletion follows section 4 (edit beats delete; a told-about outcome, never a silent loss). The merge base is a *snapshot*, stored per device (below) — never recomputed from history, never needed from the server beyond the base blobs themselves, which are fetchable by id as ordinary blobs.
- Two devices publishing manifests concurrently (both based on the same parent) produce a fork: the server sequences both (7.5), the second device to sync merges its snapshot with the first's merge-manifest (base = common parent snapshot) and publishes a merge manifest whose `parents` name both heads. No update is lost, because blobs are immutable and only manifest *entries* contend, and entry contention is exactly the three-way merge above. This settles the draft's conflict open question.
- Rollback detection: a manifest names its parents by id, and each device pins `(head_manifest_id, cursor)` locally. A server that drops the newest manifests makes the pinned head unreachable from the presented history; a device that sees its pinned head go missing refuses to apply the presented history and says so in the status line. A *fresh* device has no pin — pairing (7.2 step 3) shows it the head fingerprint out-of-band as part of the compare-code, covering the join case.

**Change log and cursor.** The server assigns each committed blob (data or manifest) a per-vault sequence number, strictly increasing, gap-free *as presented to one vault* (a concurrent PUT may interleave; the log is the total order clients fold). `GET /v1/vaults/{id}/changes?since={cursor}&limit=500` returns `{changes:[{seq,blob_id,size,kind}], next_cursor, has_more}`. The cursor is the last applied `seq` as a decimal string; clients treat it as opaque and store it verbatim. `since=0` replays from the beginning. A cursor older than the server's retained log (deploy doc: 90 days of sequence entries, then pruned) returns `410` with a `resync_from_snapshot` code: the client discards its base, re-folds from the latest snapshot manifest, and continues — correctness never depends on the log being eternal.

**Where the merge base lives.** Per device, outside the synced folder, in app-data state (`delu-sync/<vault_id>/state.json`: cursor, head manifest id, reconstructed snapshot map; plus an append-only upload journal, 7.6). Native: the app-data/settings area beside `delu-sync.json`; web: OPFS. It is never synced and never inside the user's notes folder. If it is lost, the device re-derives it: latest snapshot manifest + `since=0` fold. Base *file contents* are fetched by blob id on demand; an optional bounded (32 MiB, LRU) local cache of recently merged base texts is a pure optimisation and may be dropped at any time.

**No common ancestor** (two vaults started apart, or a base lost irrecoverably): the existing section 4 rule applies — merge as if both sides added every file, base empty.

### 7.5 Protocol

Base URL is the server the person typed or accepted (7.6); paths below are relative to it. All bodies are the envelope bytes for blob calls; JSON for control calls. Every error is `{"error":{"code":"…","message":"…"}}` with a machine code clients branch on and a sentence they may show.

| Call | Auth scope | Meaning |
|---|---|---|
| `POST /v1/vaults` | Creator signature over the body; creation throttle (below) | Create a vault. Body: `{vault_id, ed_pub, x25519_pub, slot (opaque, ≤4 KiB), evk}`. Returns `201 {vault_id}`; `409 vault_exists` if the id is taken |
| `GET /v1/vaults/{id}/devices` | `read` | List enrolled device fingerprints, scopes and public keys. (The server necessarily knows these; they are pseudonyms, 7.1) |
| `POST /v1/vaults/{id}/devices` | `admin` | Enrol a device directly (the pairing approval of 7.2 lands here server-side, with its wrap payload) |
| `DELETE /v1/vaults/{id}/devices/{fingerprint}` | `admin` | Revoke a device (7.2) |
| `PATCH /v1/vaults/{id}` | `admin` | Replace the slot and `evk` (rotation, 7.2); body is signed |
| `POST /v1/vaults/{id}/pairings` | `write` | Open a pairing session (7.2); returns expiry |
| `GET /v1/vaults/{id}/pairings/{pairing_id}` | `write` | Poll a session: pending keys, compare-code inputs, status |
| `POST /v1/vaults/{id}/pairings/{pairing_id}/join` | Pairing code | Submit pending keys (7.2 step 2). Rate-limited per session and per IP |
| `POST /v1/vaults/{id}/pairings/{pairing_id}/approve` | `write` (`admin` when granting `admin`) | Approve with wrap payload; promotes the device |
| `GET /v1/vaults/{id}/pairings/{pairing_id}/join-status` | Self-signature of the pending key | Collect the wrap payload once |
| `GET /v1/vaults/{id}/recovery-challenge` / `POST /v1/vaults/{id}/devices/recovery` | EVK proof (7.2) | Passphrase-recovery enrolment (slice 3) |
| `PUT /v1/vaults/{id}/blobs/{blob_id}` | `write` | Store one envelope (≤ 2 MiB). Create-only and idempotent: same id + same bytes → `200`; same id + different bytes → `409 blob_conflict`; oversize → `413 too_large` |
| `GET /v1/vaults/{id}/blobs/{blob_id}` | `read` | Fetch an envelope; `404 not_found`, `410 gone` after deletion |
| `GET /v1/vaults/{id}/changes?since=&limit=` | `read` | The sequenced feed (7.4); `limit` ≤ 500 |
| `GET /v1/vaults/{id}/nudge` (WebSocket upgrade) | Signed upgrade (below) | One message per commit: `{"changed":<seq>}` — no ids, no sizes. Optional in every sense (7.6) |
| `DELETE /v1/vaults/{id}/blobs/{blob_id}` | `admin` | Delete one blob now (garbage collection, 7.4/deploy doc). Other devices holding a reference get `410` and re-merge from their snapshots |
| `DELETE /v1/vaults/{id}` | `admin` | Delete the vault: soft-delete now, hard purge after a 7-day grace (exact table below) |

**Authentication without accounts: signed requests.** Headers on every authenticated call: `X-Delu-Device` (fingerprint: base64url of `SHA-256(ed_pub)[0..16]`), `X-Delu-Timestamp` (Unix ms), `X-Delu-Nonce` (16 random bytes, base64url), `X-Delu-Signature` (base64url Ed25519 over the canonical string below).

```text
delu-sync-v1\n<METHOD>\n<path>\n<hex SHA-256(body)>\n<timestamp>\n<nonce>\n<fingerprint>
```

The server checks, in order: device enrolled and not revoked → scope allows the call → timestamp within 5 minutes of server time → nonce unseen (stored per vault until it ages out of the window) → signature. Any failure is `401`/`403` with a specific code (`bad_signature`, `replay`, `revoked`, `wrong_scope`); clients never retry these (below). There are no cookies and no bearer tokens to steal from a server log or a browser profile: a leaked signature is worthless after five minutes and only for the exact call it signed. Blob *reads* may be authorised against a ≤60-second cached copy of the device list (integrated servers do this to keep reads off the ordering path — deploy doc §3); writes, enrolment, revocation and deletion always check the authoritative record. The 60-second read-after-revoke window is stated in 7.1/7.2, not hidden.

The WebSocket upgrade uses the same signature carried in `Sec-WebSocket-Protocol: delu-sync-v1.<fingerprint>.<timestamp_ms>.<nonce>.<signature>` — browsers cannot set custom headers on a WebSocket, and a signature in the URL would land in access logs. The signature covers `GET\n/v1/vaults/{id}/nudge` like any other call and is single-use within its five minutes.

**Browser requirements (the web build is wasm).** The client path is one Rust code path over the existing `HttpClient` port (`crates/delu-ports/src/http.rs`: `reqwest` native, `fetch` in the browser) — no raw sockets anywhere. Consequences the protocol is designed around: no custom header is a problem (`fetch` sets them fine); file downloads arrive whole-body in `HttpResponse.body` and uploads go whole-body in `HttpRequest.body`, so the 1 MiB chunk cap (7.4) also bounds client memory; CORS is the server's job — the reference server answers preflights and allows any origin with explicit allowlist configuration on self-hosted instances, because authentication is by signature, not cookies, so `Access-Control-Allow-Origin: *` carries no ambient authority. A self-hosted operator who prefers an origin allowlist sets one in config; the protocol does not depend on it. HTTPS is required except for loopback (a browser refuses mixed content and signed requests over plain HTTP to a public host are pointless anyway).

**Cursor, conflicts, retries.** Upload order inside a round: data blobs first (any order, resumable), manifest last (the commit). Re-running a round is always safe: blob PUTs are idempotent, the manifest is content-addressed by its random id, and a repeated manifest commit is a no-op the server sequences once per distinct id. A client that crashes after uploading blobs but before the manifest leaves orphans, which garbage collection reclaims (deploy doc §9) — never incorrectness. Two clients racing manifests produce the fork of 7.4, resolved by merge on the next sync of either; the server never rejects a manifest for concurrency reasons.

Retry rules (client): retry only transport failures, `429`, and `5xx`, with exponential backoff 1 s → 60 s cap, jitter from caller-supplied entropy, honouring `Retry-After` when present; stop immediately on `401`/`403`/`409`/`413`/quota errors and surface the plain sentence. Backoff runs on the platform's timer adapter; while the app is at rest nothing retries (Article 2 — a failed sync waits for the next trigger, 7.6).

**Rate limits and quotas** (hosted defaults; self-hosted servers configure the same knobs — deploy doc §6):

| Limit | Hosted default | Code when hit |
|---|---|---|
| Vault storage | 256 MiB of envelopes per vault | `429 quota_exceeded` on PUT; reads and sync continue |
| Vault creation | 5 per IP per day and a global operator-set ceiling; signups can be closed entirely | `429 rate_limited` |
| PUT rate | 120/min per vault | `429 rate_limited` + `Retry-After` |
| GET blob rate | 600/min per vault | `429 rate_limited` |
| Changes poll | 60/min per vault (the nudge exists so this is rarely reached) | `429 rate_limited` |
| Pairing join attempts | 5 per session; 20/min per IP across sessions | `429 rate_limited`, session invalidated at 5 |
| Recovery enrolment | 5/hour per vault, 20/day per IP | `429 rate_limited` |
| Single envelope | 2 MiB (data); 16 MiB (manifest — only snapshot manifests approach it; see 7.4) | `413 too_large` |

These numbers are the abuse floor, not product limits: a 2,000-note, 20 MB vault syncing 200 edits a day uses roughly 4,000 PUTs a month (deploy doc §2) — two orders of magnitude under the PUT ceiling. The quota exists so one vault cannot become everyone's hosting bill. Its size is derived in deploy doc §11 Q2 from measured library sizes ((20 MB text + ~100 MB attachments) × 2 history headroom ≈ 256 MiB): a product choice for abuse containment, since no Cloudflare limit binds at that size and storage at a full quota is under half a cent per vault-month.

**Deletion, exactly.**

| Action | What is deleted | When | Undo |
|---|---|---|---|
| Delete one blob (`admin`) | The envelope bytes from blob storage; the sequence entry is kept (clients must still learn the id is gone) | Immediately | None, server-side. A device that still holds the plaintext can re-upload it as a new blob |
| Revoke a device (`admin`) | The device's public keys and scopes | Immediately for writes; blob reads within 60 s | Re-pair the device (7.2) |
| Delete the vault (`admin`) | Everything: device records, slot and `evk`, change log, every envelope | Soft-delete immediately (all calls `410 vault_deleting` except a signed cancel), hard purge — blob objects and database rows physically removed — 7 days later, driven by a server alarm/sweep | Within the grace: an `admin` device can cancel. After purge: never, by anyone, including the operator's own tools (backups, deploy doc §9, exclude deleted vaults within one backup cycle) |

Deletion by a malicious or compromised server cannot be forced; the guarantee is: an honest server purges on this schedule, and the client copy (7.7) never says more than that.

**Do not double up:** if the app detects another sync working on the same folder (built-in git sync on, or Syncthing/Dropbox conflict copies appearing — `detect_conflict_copy`, section 4), Settings and the status line warn and offer to pause Delu Sync for that folder (7.6). Two engines writing one folder is how notes get hurt; the warning is a feature, not a nag.

### 7.6 Client in the app

One Rust client path on desktop, Android and web, per the brief: merge planning is pure (`delu-sync` manifest fold + sections 3–4 merges, `delu-crypt` envelopes), IO goes through existing ports (`Vault`, `HttpClient`, `SecretStore`, `Clock`, `IdGen`, plus the new `RandomSource` and a `SyncStateStore` port for the 7.4 state — native adapter: app-data files; web adapter: OPFS). The app glue is a new module beside the git sync UI (`apps/delu-pad/src/delu_sync/`), reusing its `Status` line, conflict banner and merge view verbatim: a Delu Sync conflict is the same `Item`/`MergeOutcome` shape, so the person sees one sync story, not two.

**Where it plugs in.**

- Settings › Sync gains a **Delu Sync** block under the built-in git block: server address (empty = the hosted default once the owner names one; any self-hosted URL works, exactly like a git remote), **Turn on Delu Sync** (consent sheet, 7.7), **Add a device**, **Remove a device…**, **Delete vault on server…**, and the same device-name field git sync has. Vault key material is never shown; the passphrase is asked at creation and at recovery/rotation only.
- Status line: the existing sync status (`off · waiting · syncing… · synced {ago} · {n} to look at`, `apps/delu-pad/src/delu_sync/model.rs`) is shared; Delu Sync adds only its own failure sentences ("Delu Sync couldn't reach {host}", "this device was removed from the vault").
- Conflict banner and merge view: unchanged. Callouts, conflict copies and the keep-this/keep-other/keep-both choices are the same objects git sync produces (§§3–5).

**When it runs (power budget, Constitution Article 2 — no polling at rest).** Sync rounds start on: app start, window focus returning, local edits settling (the same 120-second debounce shape as git's `CommitDebounce` — one scheduled wake-up, nothing before it), app quit with pending changes, a received nudge, manual **Sync now**, and the browser `online` event. There is no timer while idle, no heartbeat, and no reconnect loop: a dropped nudge socket is re-established at the next trigger, not retried in the background. Automatic rounds respect the reader's battery gates where the platform reports them (on battery / low-power: defer except on quit and manual — a Settings row, default defer). A round is: pull (changes → blobs → manifest fold → three-way apply) then push (snapshot diff → blob uploads → manifest commit), the same order as git sync's commit/pull/push (§5), and it never blocks typing: file IO and network run off the UI path, long vaults are sliced with a budget, progress text changes at most once a second.

**Offline queue.** Pending work is a journal (`SyncStateStore`, append-only, fsynced before the round is considered started): changed paths noticed since the last synced snapshot, in order. Offline edits coalesce by path (latest content wins; the journal records the path and its current hash, not copies of text). On reconnect the round replays idempotently (7.5): already-uploaded blobs return `200`, the manifest commits once. A journal that survives a crash is the reason a kill during first sync resumes instead of restarting.

**First sync of a large vault.** Creation uploads everything not already superseded — for the reference 2,000-note/20 MB library, ~2,000 small PUTs and ~3,000 manifest-entry bytes of metadata, minutes at worst on a slow link, with a countable, cancellable progress line ("Syncing… 1,240 of 2,000 files", the same vocabulary as the embedding download) and journal resume across restarts. Joining an existing vault downloads the same way. Nothing is ever deleted locally by a first sync: the base starts empty, so local files and remote files merge under the both-added rule (7.4) and conflicts keep both copies.

**The web build.** This is the web build's sync story (git has no CORS story there, §3.3 of the brief): OPFS vault ⇄ Delu Sync, one code path, `fetch` adapter, chunk cap bounds memory. Two honest limits, both surfaced in copy rather than papered over: (1) the browser `SecretStore` is session-only until the encrypted browser store lands, so `VK` lives in memory after an unlock (passphrase, or a pairing) and the tab must unlock again after reload — the Settings row says "unlock on this tab"; (2) Safari may evict OPFS storage, so the web build must treat the server copy as the durable one and re-download on an empty vault without drama (empty base, pull everything).

**Pairing UI.** QR display is drawn by the app (a small encoder crate is a slice decision; licences must pass `deny.toml`); QR *scanning* uses the platform camera where one is already plumbed (Android first, browser `getUserMedia` second) and manual code entry everywhere. The compare-code check (7.2 step 3) is a blocking step in the approval sheet with both codes in the same human format — it is the security model, so it gets the consent sheet's prominence, not a toast.

### 7.7 Privacy copy (exact wording drafts)

Voice: the existing consent-sheet voice — named host, named data, one decision, remembered per library. Final text is the owner's, but these drafts are the spec's commitment to what will be said; code copy defaults to them.

**Turning it on (consent sheet, before the first upload):**

> **Delu Sync**
> Delu Sync keeps an encrypted copy of this folder on {host}. Your notes are encrypted on this device first. The server gets scrambled blobs with random names — never your file names or your words. It can see blob sizes, times, and how many changes you make.
> If you lose your passphrase and remove every device, the cloud copy can't be opened again. Your files on this device are not affected.
> {host} is {Delu's hosted server / a server you chose}. Nothing is uploaded until you turn this on.
> [Turn on Delu Sync] [Not now]

**What's stored (Settings › Sync › Delu Sync, always visible while on):**

> On {host}: encrypted note blobs and a change list (random ids, sizes, times), this vault's device public keys, and the passphrase slot (scrambled, useless without your passphrase). Not stored: file names, note text, your email — there is no account.
> Hosted vaults get 256 MB. Your server, your limits. [Delete vault on server…]

**Removing a device:**

> {device} can no longer sync. It keeps whatever it already downloaded — removing it can't reach into a device you don't have. If it was lost or stolen, rotate the vault key too. [Remove device] [Cancel]

**Deleting the vault:**

> This permanently deletes the encrypted copy on {host}: every blob, the change list, and the device keys. The server purges it within 7 days; you can cancel any time before the purge. After that it cannot be undone or recovered — by us either.
> Files on this device are not deleted.
> Type DELETE to begin. [Delete vault] [Cancel]

**Costs:** the hosted service is free within the quota above at launch (recommendation, deploy doc §11 Q1 — if that changes, this block changes in the same release, before the new price applies to anyone). Self-hosting costs whatever the person's server costs.

**Network listing:** before any shipped build names a hosted sync host, it gets a row in `docs/architecture/network.md` and `cicd/network-allowlist.txt` with the owner's sign-off (Constitution Article 6). A user-typed self-hosted URL needs no row, exactly as user-typed git remotes don't.

### 7.8 Boundaries

Delu Sync never merges on the server, never names a file server-side, and never asks for an account. Real-time collaboration (CRDT), blob packing (many small notes per PUT — the cost lever in the deploy doc §4), resumable chunk uploads, and manifest sharding past ~20,000 files are all explicitly later; each needs its own spec revision, not a silent extension. What ships first is §10's slices in the deploy doc, in order, each with its acceptance tests.

## 8. Rules for anyone writing another client

1. Never rewrite a note you were not asked to edit. Change only the bytes of the block that changed.
2. Never delete a line from an annotation log. Append events; merge by union.
3. Never write conflict markers into a note. Use the callout and a conflict copy.
4. When in doubt keep both.
