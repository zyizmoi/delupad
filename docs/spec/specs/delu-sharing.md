# Delu sharing: end-to-end encrypted sharing by link

*Status: specified, not built. Owner decision, 11 Dec 2026: sharing is end-to-end encrypted (E2EE) by link. The note key travels in the URL fragment (after `#`), which browsers never send to the server. Anyone with the link opens the note in the Delu web build (the same Rust code in wasm) and decrypts it there. No account. The server stores ciphertext only.*

*This spec builds on [sync-protocol.md §7](../sync-protocol.md) (Delu Sync model A: envelopes, signed requests, deletion schedule) and [delu-sync-deploy.md](delu-sync-deploy.md) (one Rust server core, two adapters, costs). Sync models A and C are compared in [delu-sync-options.html](delu-sync-options.html). Revised 11 Dec 2026 after the review, owner decisions: sharing ships on model A, **read links first, edit links only after §4.1's safeguards**; one note, never folders; **no passphrase on share links in v1** (§2.5 is Later); expiry defaults are **never for read links, 30 days for edit links**; recipient edits auto-merge only with a verified inner signature, a 30-day local pre-image and a visible "Edited by …" notice with undo (§4.1). "Last opened" is cut from v1 (Later). A server-readable per-note mode is out of scope now. §9 leaves a seam for it and designs nothing.*

---

## Decision summary

| Question | Decision (owner, 11 Dec 2026) |
|---|---|
| Ship on model A (rounds + three-way merge) or wait for model C (Loro live co-editing)? | Model A now. **Read links first; edit links only after §4.1's signature/pre-image/notice safeguards land.** Revisit C when the sync model-C spike (§3) passes; links survive the move. |
| What does v1 share? | One note's text. Not a folder, not annotations, not local image files (§1). The link carries the file name only, never the folder path (§§1.1, 2.6). |
| Read link vs edit link | Same content key in both. Only the edit link also carries a write signing key (§2). The guarantee that a read link cannot write is the **inner manifest signature** (§§2.2, 2.6): the owner's client verifies it locally before merging, whatever the server claims. |
| Passphrase on a link | **None in v1** (Later, §2.5). Treat the link as the password. |
| Expiry | **Read links: never by default. Edit links: 30 days by default.** The sheet picker offers 7 days, 30 days, or never; choosing never for an edit link shows a warning (§1.1). |
| Recipient edits | Auto-merge into the owner's `.md` on the owner's next sync round **only with** a locally verified inner signature, the owner's current file saved locally for 30 days first, and a visible "Edited by {label}" notice with undo. Without the verified signature the version is held as a conflict copy, never applied (§4.1). |
| Hosted cost | A share is note-sized. Roughly 40 PUTs and 300 GETs per active share per month, under 0.1 US cents per share per month at 100,000 shares on Cloudflare (§5). Free on the owner's Free account in v1, same position as deploy doc §11 Q1. |

## 1. What the user sees

### 1.1 Sharing a note

From a note: **Share…** opens a sheet for that one note.

- **Copy read link.** Anyone with this link can read the note in a browser. No Delu install, no account.
- **Copy edit link.** Anyone with this link can also change the note (§4 says how changes merge back).
- **File name (the note's name only, never its folder).** Shown editable in the sheet; it becomes the recipient's default save name (§2.6). The sheet states that the note's properties travel with it (§1.1).
- **Expires.** Read links: never (default), or 7 or 30 days. Edit links: **30 days (default)**, or 7 days, or never — never for an edit link carries a warning line in the sheet.
- **Revoke read access…**, **Revoke edit access…**, **Delete share…** for a share that already exists. §7 gives the exact copy.

The sheet states three things before the owner copies anything, in plain words:

> Anyone with this link can read this note. Treat the link like a password. It opens in a browser, with no account and no Delu installed.
>
> Revoking stops this link working from now on. It cannot take back copies anyone already made.

And two more lines when they apply. Properties travel with the note, stated plainly:

> This note's properties (frontmatter) travel with it. Its folder path does not. The link carries the file name only.

When the note references local image or PDF files, one more line, because v1 shares note text only:

> 2 files this note links to will not travel with it. The note still reads, with broken picture placeholders.

The owner sees a list of active shares in Settings: note name (local only, never sent anywhere), read or edit, created date, expires date if set, and a button per action above. There is no "last opened" in v1 (Later, §10): the public record carries no such field, and showing opens to every link holder would need the access log the threat model rules out. §4 covers attribution.

### 1.2 The recipient, no Delu installed

1. The link opens the Delu web build at `/s/<share_id>` (§6). The server that serves the page sees the path, never the fragment.
2. The page loads the same wasm app as the normal web build. There is no separate reader (§6.1).
3. The app reads the key from the fragment, scrubs it from the address bar, fetches ciphertext from the share server, decrypts in wasm, and opens the note.
4. A read link opens read-only. Editing controls are absent, not greyed out. A plain line at the top says so: "Shared note · read-only · anyone with the link can read this".
5. An edit link opens editable, with the same line naming it an edit link.
6. **Save a copy** writes the decrypted `.md` into the browser library (OPFS) or a folder the recipient picks. Default filename is the file name inside the encrypted manifest (§2.6) — never a folder path — editable before saving. Saving a copy is a local file save by a person. It is not a sync. Nothing uploads.
7. **Open in Delu app** (only shown as a button, §1.4) hands the same link to the native app if one is installed.

No sign-up form appears at any step. No email field. If the browser cannot run the web build (no wasm, no WebGL2), the page says so in one sentence and points at the desktop download. There is no server-rendered fallback in v1, because the server holds ciphertext and cannot render the note.

### 1.3 The recipient, with Delu

- **Web build, already open in another tab.** Pasting the link into the tab address bar is the path. The app detects a `/s/…` URL on load (§6) and opens the share. Reloading the tab asks for the link again, because the key lives in memory only (§2.7).
- **Native app.** §1.4.
- A recipient who has Delu Sync on can also **Save a copy to my library**, which places the `.md` in their vault folder as an ordinary file they own. From then on it is their note, synced by whatever they use. The share link is not needed again.

### 1.4 Opening a link in the native app

v1 has two paths, both using the same fragment format (§2.4):

1. **Paste into the app.** Settings › Sharing › **Open a share link…** takes the pasted https link, reads the fragment locally, shows the host named in the fragment (`h`, §2.4) and asks before connecting when it is not the default hosted host or one the person has used before, then fetches and decrypts as in §1.2, and offers **Save a copy** or, for an edit link, **Edit shared note** (edits upload signed, §4).
2. **`delu://share#…` deep link.** The web page's **Open in Delu app** button navigates to `delu://share#<same fragment>`. The OS opens the installed app if the scheme is registered, and does nothing visible otherwise, so the button is a convenience, never the only path. The fragment in a custom-scheme URL carries the same leakage risks as a browser history entry (§2.7). The app scrubs nothing it cannot reach; it treats the pasted or handed-over link as the credential it is.

Automatic https handling (Android App Links, iOS universal links) is platform glue for a later slice (§8). It changes which app opens, not the protocol. iOS has no native Delu app (BRIEF §1), so iOS recipients use the web build.

### 1.5 Revoking and expiry, as seen by each side

| Action | Owner sees | Recipient with the old link sees |
|---|---|---|
| Revoke edit access | "Edit links stopped. Read links still work." | Opens read-only? No. The old edit link still reads the note (the content key is unchanged, §2.2) but saving gets a plain refusal: "This edit link was revoked. You can still read this note." |
| Revoke read access (full revoke) | "This link stopped working. Anyone who already copied the note keeps their copy." | "This link no longer works." The server stops serving (§7). |
| Expiry reached | Share row shows "Expired {date}". | Same sentence as full revoke. |
| Delete share | Row gone after confirmation. | Same sentence. |

Revoking edit access and revoking read access are different actions with different costs (§7). The sheet must not blur them, and both carry the same last sentence: revoking stops future access and cannot unshare a copy someone already made.

### 1.6 Folders, later

v1 shares one note. A folder share is a named later slice (§8, SH6), not a hidden option in v1. The reason is scope, not protocol: a folder share needs a subset manifest, per-file quotas, and a decision about whether subfolder names travel to every recipient. The share record (§5) already carries a `kind` byte that is `1` (one note) in v1, so folder shares can arrive without renumbering anything. Nothing else in this spec assumes one note except the manifest in §2.6, which names its note blob directly.

What v1 leaves behind, stated at share time (§1.1): local attachments the note links to, and the note's annotation log (`.delu/annotations/<id>.jsonl`). Annotations stay out because margin notes are the owner's private layer. Sending them by default would hand every read-link holder the owner's replies and dismissals. An owner opt-in to share annotations is a later slice with its own consent copy.

## 2. Crypto and the link

### 2.1 Keys

Three keys per share. None of them is the Delu Sync vault key. Sharing works with no vault; when the owner also has a vault, the share record (including `CK` and `OK_priv`) syncs between the owner's devices as a secret bundle (§2.3), so any of the owner's devices can merge recipient edits, revoke or delete — not only the device that made the share.

| Key | What it is | Lives where | In the link? |
|---|---|---|---|
| Content key `CK` (256-bit random) | Encrypts every note blob and the share manifest, via HKDF subkeys per epoch (same envelope shape as sync-protocol §7.3) | Owner: app `SecretStore`, keyed by `share_id`, and — with a Delu Sync vault — in the vault's synced secret bundle (§2.3). Recipient: page memory only (§2.7) | Yes, in both read and edit links (`ck`) |
| Write key `WK` (Ed25519 keypair) | Signs every write (blob PUT, manifest PUT), including the signature *inside* each share manifest (§2.6) — the signature the owner's client checks before merging. The server stores only `WK_pub` and its fingerprint | Recipient editor: page memory only. Owner: public half only, after showing the edit link once (§2.3) | Private half (`wk` seed) in edit links only |
| Owner key `OK` (Ed25519 keypair) | Signs create, revoke, rotate, expiry change, delete, and the owner's own share manifests (§2.6). The server stores `OK_pub` | Owner only: `SecretStore`, or the vault secret bundle (§2.3). Never in any link | No |

`share_id` is 128 bits of randomness, Crockford base32 (26 characters), same form as `vault_id` and `blob_id` in sync-protocol §7.4. It routes requests and authorises nothing by itself (§5). It carries no timestamp and no meaning.

### 2.2 Read link versus edit link

A read link carries `CK`. An edit link carries `CK` and the `WK` private seed. That is the whole difference in the link, and three mechanisms keep it honest — listed in the order that matters, because the first two are the ones that survive a hostile server:

1. **By the inner manifest signature (the guarantee).** Every share manifest is signed inside its envelope with `WK` (recipient versions) or `OK` (owner versions), and the owner's client verifies that signature against keys it holds locally — `WK_pub`/`OK_pub` from its own share record — **before merging anything** (§§2.6, 4.1). `CK` alone cannot produce either signature. Anyone holding `CK` who also controls or compromises the server therefore still cannot forge a version the owner's client will apply; an unverifiable version is held as a conflict copy, never merged (§4.1).
2. **By the client types.** `CK` cannot produce an Ed25519 signature, so a read-link holder's client has nothing to sign with: `ShareReadCap` exposes decrypt only, `ShareWriteCap` adds `sign_write` (§8, SH1 acceptance).
3. **By the server (defence in depth, not the guarantee).** Every PUT must carry a valid signature (§7.5 canonical string, reused) from `WK_pub` or `OK_pub`. §5 gives the endpoint scopes. An honest server refuses read-link writes here too, but no client relies on that alone.

Revoking edit access deletes `WK_pub` server-side (or replaces it, §7). The old edit link still decrypts, because `CK` is unchanged, and its writes fail from that moment. Cutting read access for a person who held an edit link requires rotating `CK` (§7), because that person knows `CK`.

### 2.3 What the owner stores, and the show-once rule

The owner stores `CK` and `OK_priv` per share in `SecretStore`. **With a Delu Sync vault, the share record also syncs between the owner's devices**: a small JSON record `{share_id, ck, ok_priv}` (plus `wk_pub`, the note's file name and its `id:` when known, §2.6) sealed as a vault secret-bundle blob (envelope kind 4, sync-protocol §7.3) and referenced from the vault manifest under a reserved path. It is never a vault file: git and folder sync must not carry `CK` in the clear, so the bundle lives only in Delu Sync's envelope space. Any enrolled device can then unseal it on sync and merge, revoke or delete the share. Without a vault, the record is device-local: only the creating device can do those things, and the sheet says so. Losing `OK_priv` on every device means losing the ability to revoke or rotate that share, so expiry (§1.1 — 30 days by default for edit links) is the backstop and §7 states the consequence plainly. On a device whose store for share keys is session-only (a web tab without persistent key storage), creating a share forces an expiry (30 days for a read link, 7 days for an edit link) with a warning, because the share would otherwise become unrevocable at reload.

The `WK` private seed is shown once, when the edit link is created. The owner keeps `WK_pub` and its fingerprint (base64url of `SHA-256(WK_pub)[0..16]`, the same fingerprint form as device keys) so the shares list can name edit links ("Edit link · ·Af3K…"). Copying a lost edit link is impossible by design. Issuing a new one is a write-key rotation (§7), which is cheap and immediate.

### 2.4 Link format

```text
https://<web-host>/s/<share_id>#v1.<base64url JSON>
```

The path carries `share_id` only: no key, no note name, no title. The fragment JSON:

```json
{"v":1,"h":"https://sync.example","id":"<share_id>","e":1,"ck":"<43 chars>","wk":"<43 chars, edit links only>"}
```

| Field | Meaning |
|---|---|
| `h` | Share server base URL. Absent means the hosted default compiled into the web build (§5). A self-hosted link names its server here. |
| `id` | Repeat of the path `share_id`, so the native app (§1.4) and a pasted link work without a path. A mismatch fails closed with a plain sentence. |
| `e` | Key epoch (§7). The client compares it with the server record before fetching blobs. A mismatch means the link was rotated (§2.6). |
| `ck` | `CK`, 32 bytes, base64url. |
| `wk` | `WK` private seed, 32 bytes, base64url. Edit links only. |

Rules a client must follow: exact byte lengths for `ck` and `wk` or the link is refused ("This link looks incomplete."); unknown fields ignored (a newer version may add one); the fragment is read once into wasm memory, then scrubbed (§2.7), and never logged, never put in a URL query, a title, `localStorage`, `sessionStorage`, or console output (Constitution Article 6, rule 9).

Lengths: a read link is about 130 characters, an edit link about 175, with a short hosted `h` or none. Long links are the cost of capability in the URL. Shortening them by moving key material to the server would put the key where the server can read it, which is the thing this design exists to avoid.

### 2.5 Passphrase links (Later — not in v1)

Owner decision, 11 Dec 2026: no passphrase on share links in v1. The link is the credential; expiry and revocation bound it (§7). The design is kept here so a later slice does not reinvent it badly:

- The bundle `{"ck": …, "wk": …}` (§2.4) is wrapped instead of carried in the clear: `{"v":1,"h":"…","id":"…","e":1,"s":"<16-byte salt>","n":"<24-byte nonce>","wp":"<ciphertext>"}` under `HKDF-SHA256(Argon2id(passphrase, salt), "delu-share-pass-v1")`, XChaCha20-Poly1305, nonce `n`. `h`, `id` and `e` are bound as AAD, so a wrapped bundle cannot be retargeted to another host, share or epoch. Argon2id parameters follow the recovery slot's accepted range (sync-protocol §7.2).
- The passphrase offered in the sheet is **generated** (four words), never typed-and-hoped: a human-chosen passphrase faces the same offline guessing as any typed secret, and the vault's recovery key set the precedent — generated secrets, shown once.
- Derived on the recipient's device only, before any blob fetch; a wrong passphrase fails AEAD, indistinguishable from a damaged link.

Use case when it ships: post the link in a chat, send the passphrase by voice.

### 2.6 Envelopes and the share manifest

Blobs reuse the sync-protocol §7.3 envelope, with share domain separation:

```text
header (27 bytes, plaintext)        ciphertext
┌─────────────────────────────┐     ┌──────────────────────────────────┐
│ version u8 | kind u8 | epoch u16 BE | nonce 24 B | XChaCha20-Poly1305 │
└─────────────────────────────┘     └──────────────────────────────────┘
kind: 1 = note data blob, 2 = share manifest
```

- Key: `HKDF-SHA256(CK, "delu-share-blob-v1" || epoch)`.
- AAD: `"delu-share-blob-v1" || share_id(16 B) || blob_id(16 B) || header[0..4]`. A blob moved to another share, relabelled, or moved across epochs fails authentication.
- Plaintext: `original_length u64 LE || content || zero padding to a multiple of 16 KiB`. One note is one blob up to 1 MiB; above that, fixed 1 MiB chunks, listed in order, as in §7.4. A note over 1 GiB cannot be shared in v1, same cap as Delu Sync.
- The manifest is one small encrypted JSON object per version, and it is the commit point, exactly as in §7.4:

```json
{"v":1,"parents":["<manifest_id>"],"epoch":1,"at":<client ms>,
 "by":"<author label>","wk":"<writer fingerprint>",
 "name":"Plan.md","note":{"b":["<blob_id>"],"sz":8123,"h":"<sha256hex>"},
 "id":"<note ULID, when known>","sig":"<base64url Ed25519>"}
```
`name` is the **file name only**, inside the encryption. The server never sees it; link holders see the file name and nothing about the owner's folders (§1.1: the sheet shows it editable, and states that properties travel but the path does not). `h` is the plaintext SHA-256 of the note, the same field shape as sync-protocol §7.4, so identical versions compare without downloading. `by` is the self-chosen label of §4. `wk` is `WK_pub`'s fingerprint for recipient versions and the owner's `OK` fingerprint for owner versions, so the owner can tell link edits from their own edits (§4). `sig` is an Ed25519 signature by `WK` (recipient) or `OK` (owner) over the canonical JSON of the manifest without the `sig` field — **inside the envelope**, so it is the one guarantee a hostile server cannot forge around (§2.2): the owner's client verifies it against the keys in its own share record before merging (§4.1). `id` ties the share to the note across renames: share creation ensures the note carries an `id:` line (adding one if it has none — the only change creation ever makes to the file), and the record stores it; the file name is display, the `id` is identity.

Applying a remote version starts with verification, then is the §7.4 three-way snapshot merge reduced to one path (§3.1, §4.1): check `sig` locally first; only a verified version is ever merged. The server sequences manifest PUTs and never opens one — which is exactly why the signature must be inside the envelope, not only on the request.

### 2.7 Where the key can leak, and what v1 does about each

| Leak path | Reality | Mitigation in v1 |
|---|---|---|
| Server logs, analytics, referrer | Browsers never send the fragment to a server. The web host already sends `Referrer-Policy: no-referrer` (`platforms/web/_headers`, `/*` block), so navigation away from the share page carries no referrer either. | Keep the `/*` headers on the `/s/…` route. The share page adds no outbound links with titles or URLs that contain keys (there are none to add). |
| Browser history, including synced history | The fragment is part of the URL the browser records on navigation. Some browsers sync history to an account. The key can leave the device this way before any page code runs. | The page JS reads `location.hash` once, hands it to wasm, then calls `history.replaceState` with the bare `/s/<share_id>` path immediately (§6). This scrubs the live entry and the back-button trail. It cannot claw back a history entry a browser already synced in the seconds before the scrub. The spec states this limit; the copy (§1.1) tells owners to treat the link as a password. Memory-only keys (§1.2) mean a scrubbed history entry is useless on reload without re-pasting the link. |
| Chat link previews | Preview fetchers request the URL without the fragment. They see `/s/<share_id>` and a generic page. The note title is never in the path or the page title (§6), so a preview cannot show it. | Generic title and description on the share route, same shell as the app. |
| The pasted link itself | Anyone who sees the message text holds the capability. This is inherent to sharing by link. | No passphrase split in v1 (Later, §2.5). Expiry and revocation (§7) bound the window; the sheet copy (§1.1) says treat it as a password. |
| Clipboard managers, screenshots, screen sharing, shoulders | Out of the app's reach. | The share sheet's one warning (§1.1). No invented controls. |
| The recipient's own storage | Persisting `CK` or plaintext in OPFS would survive tab close and expose the note to the next user of a shared browser. | Keys in memory only. Plaintext in memory only, unless the recipient explicitly saves a copy (§1.2), which is their file to manage. Safari may evict OPFS either way (BRIEF §3.3). |
| A malicious or compromised share server | Sees `share_id`, `WK_pub`, `OK_pub`, epoch, expiry, padded sizes, times, counts, IPs (§5). It cannot read notes, cannot forge `WK` or `OK` signatures — neither on requests nor inside envelopes (§2.6) — and cannot turn a read link into a write link the owner's client will apply. It can withhold or roll back data (§2.8). | AEAD everywhere; inner manifest signatures verified locally (§4.1). Owner pins the head manifest (§2.8). Revocation is a signed server record change the server must honour to stay conformant; an honest server does (§7). |

### 2.8 Rollback and withholding, stated honestly

A malicious server can serve an old version to a recipient, or nothing at all. Against the owner, the vault mechanism carries over at share size: the owner device pins `(head_manifest_id, seq)` per share in app state, and a presented history that cannot reach the pinned head is refused with a plain sentence (§7.4 of sync-protocol). A fresh recipient has no pin and receives the history shown, as with a fresh sync device before pairing. Detection, not prevention, and availability is not promised (sync-protocol §7.1). Client copy never claims more.

### 2.9 Primitives and crates

All new cryptography is pure-Rust and wasm-clean, in the new `delu-crypt` core crate specced by sync-protocol §7.3, extended with share bundles. No threads, no filesystem, no clock, no randomness inside core logic (§7.3 `RandomSource` port).

| Primitive | Crate | Licence | Wasm |
|---|---|---|---|
| XChaCha20-Poly1305 (envelopes) | `chacha20poly1305` 0.11, `default-features = false`, `alloc` | MIT or Apache-2.0 | Pure Rust |
| Argon2id (Later: passphrase-link wrap, §2.5) | `argon2` 0.6, `default-features = false`, `alloc` | MIT or Apache-2.0 | Pure Rust |
| HKDF-SHA256, HMAC-SHA256, SHA-256 | `hkdf` 0.13, `hmac` 0.13, `sha2` | MIT or Apache-2.0 | Pure Rust |
| Ed25519 signing (`WK`, `OK`) | `ed25519-dalek` 2.x | BSD-3-Clause | Pure Rust |

Licences are already allowed in `deny.toml` (MIT, Apache-2.0, BSD-3-Clause). `cargo deny check bans licenses sources` and `cargo xtask core-wasm build` are acceptance gates for the slice that adds share code (§8), and the wasm size delta is measured against the Constitution Article 1 guardrail then, not guessed here. X25519 is not needed for shares: there is no pairing wrap, because the link itself is the delivery. Loro (MIT) enters only under model C (§3.2).

## 3. Sync model: ship on A, design so C can follow

### 3.1 Model A: rounds and three-way merge

Sharing under the current Delu Sync spec (sync-protocol §7) needs no new sync model. A share is a one-note vault with link delivery instead of pairing:

1. **Owner creates the share.** Encrypts the note as blobs (`kind` 1), writes manifest version 1 (`kind` 2) signed inside the envelope by `OK` (§2.6), PUTs blobs then manifest. The manifest PUT is the commit.
2. **Recipient opens.** `GET /v1/shares/{id}` (epoch, expiry, write fingerprint), `GET …/changes?since=0`, fetch blobs, decrypt, fold manifests, open the head version. No signature needed to read (§5).
3. **Recipient edits (edit link only).** Same round shape: new note blob(s), new manifest naming the version edited as parent and signed inside the envelope by `WK` (§2.6), PUTs signed by `WK`. Nothing uploads per keystroke. The wasm client uses the same triggers as Delu Sync (sync-protocol §7.6): edit settling (120 s debounce shape), background flush on quit or tab hide (`visibilitychange` hidden) with pending changes, manual sync, `online` event.
4. **Owner pulls.** On the owner's next sync round (app start, focus return, settle, background, quit, manual), the owner fetches new versions, **verifies each manifest's inner signature locally first** (§4.1), and merges verified versions against the base: the last version both sides shared, kept per share in owner app state (base blob id plus text; one note, so the base is small). The merge is the existing `merge_markdown(base, ours, theirs)` (sync-protocol §3). Non-overlapping edits both survive. Overlapping edits produce the existing conflict callout in the note and a conflict copy named with the recipient's label (§4.1).
5. **Owner edits locally between rounds.** The owner's `.md` on disk is one side of the same three-way merge. The result is spliced back into the owner's file block by block, so external tools (Obsidian, vim) keep working exactly as they do with git sync today.

Latency, stated plainly: the owner sees a recipient edit at the owner's next round. With the app open and idle, that is about 2 minutes after the edit settles. Live co-editing does not exist in model A. Two people typing in the same paragraph step on each other and get the callout, which the owner resolves. That is the same story git sync tells today (delu-sync-options §3.1), and §3.3 weighs it.

### 3.2 Model C: Loro operations and live co-editing

Under model C (delu-sync-options §3.3), each shared note is a CRDT document. The share would carry a document id instead of blob lists:

- Edits become small operations, encrypted in batches under the same `CK`, sequenced by the same dumb server. Online recipients converge in under a second. Presence (who is editing now, cursor positions) needs ephemeral signed presence blobs, which leak online times beyond model A's metadata.
- A read link joins as an observer actor: it receives operations and applies none. An edit link joins as a writer actor. The capability split of §2.2 survives unchanged: `CK` decrypts, the actor key signs.
- What C needs that A does not: a Loro wasm spike (size against the 30 MB guardrail, metadata size per note), a `delu-crdt` core crate, CRDT-to-`.md` export by block splice, `.md`-to-CRDT import for external edits (the hard case: the owner edits the file in Obsidian while a recipient edits live, and the import diff can interleave words instead of flagging a conflict), snapshot and pruning policy, and an open socket for live mode. Power discipline confines the socket to "note on screen and live mode on" (Constitution Article 2).
- Revocation under C: stop serving operations, rotate `CK`, start a new document epoch. Copied operation logs under the old `CK` stay readable to their holder. Same caveat as §7, no better.

### 3.3 Decision: ship sharing on A, read links first

**Decided 11 Dec 2026: model A now. Read links ship first; edit links ship only after §4.1's safeguards (local inner-signature verification, 30-day pre-image, "Edited by" notice with undo) are built and tested. Do not wait for C, and do not ship edit links without those three.**

1. Read-only links are most of the value of sharing, and they need none of C and none of §4.1's merge safeguards. They ship first (deploy doc §10). Blocking them on a CRDT spike delays the feature the owner chose on 11 Dec 2026 for a transport question the owner has now settled (deploy doc §11; delu-sync-options Q1 decided: model A).
2. Model A reuses shipped-shaped machinery: `merge_markdown`, conflict callouts and copies, the banner and merge view, envelope and signing code from §7.3, and the server core from the deploy doc. The share client is one note, not a vault engine.
3. C's known costs land hardest on sharing. External-edit import races (§3.2) are the normal case for a shared note, because the owner keeps editing the `.md` file with other tools. Model A answers that case with a callout the owner resolves.
4. BRIEF §1 puts real-time collaboration in "Not in v1", and BRIEF §4.4 stages the CRDT as "only if needed". Sharing by link was not conditioned on live co-editing.
5. Nothing in §2 depends on A. `share_id`, `CK`, `WK`, `OK`, epochs, and the signed-write rule carry over to C unchanged. Under C, manifests become operation batches and snapshots; the link does not change. Shipping A first therefore spends nothing that C would waste, beyond the one-note round client, which C still needs for offline queueing.

Revisit trigger: the model-C spike passes (wasm size, metadata size, export fidelity, external-edit import) and the owner picks C for Delu Sync generally (delu-sync-options Q1). Sharing then moves transport by spec revision, not by link breakage: existing links keep working because `CK` and `WK` are transport-independent, and the server `kind` byte gains an operations kind.

## 4. Edits from recipients

### 4.1 How an edit reaches the owner's file

A recipient edit is human text typed by a person in the Delu editor, encrypted on their device, and uploaded signed by `WK` inside and outside the envelope (§§2.6, 3.1). Edit links carry real write power, so **auto-merge is conditional**: on the owner's next round (§3.1 step 4) a recipient version is applied only through these gates, in this order:

1. **Verify locally.** The owner's client checks the manifest's inner `sig` (§2.6) against `WK_pub`/`OK_pub` from its own share record before any merge. A version that fails verification — or whose signer is neither key — is **never applied**: it is held as a conflict copy beside the note (`<name> (unverified <date> <label>).md`) and the owner is told in the status line. A hostile server holding `CK` cannot pass this gate (§2.2).
2. **Save the pre-image.** Before applying any verified recipient version, the owner's current file is copied to app data, kept 30 days (the VERSIONING §6.3 pattern for migrations). Undo restores it.
3. **Merge.** No local change since the base: the owner's `.md` takes the recipient's version, by block splice (untouched blocks keep their exact bytes, sync-protocol §3 rule 1). Both sides changed different blocks (or different words): `merge_markdown` combines them. Both sides changed the same words: the conflict callout (§3 of sync-protocol) with "This device" and the recipient's label, plus the recipient's whole version as `<name> (conflict <date> <label>).md`; the existing banner and merge view resolve it.
4. **Say so, with undo.** Whenever a recipient version is applied or merged in, the status line shows **"Edited by {label}"** with an **Undo** action (restores the pre-image) for as long as the pre-image is kept. A silent overwrite is a bug, testable in SH3 (§8).
5. **Delu-owned frontmatter is not negotiable.** Recipient changes to frontmatter keys Delu owns — `id` and the relation keys — are ignored on merge; the owner's values stay. (Properties otherwise travel and merge key by key, §3 rule 4 of sync-protocol; recipients editing `id:` must not be able to detach or cross-wire the annotation log.)

Recipient edited, owner deleted the note meanwhile: the edit wins and the note is kept, and the owner is told (sync-protocol §4, edit beats delete) — for verified versions only. The reverse (owner edited, recipient deleted via edit link) has no delete operation in v1: an edit link can change text, including emptying a note, but cannot delete the share or the owner's file. Deleting the share is `OK`-only (§5). Emptying is exactly what gates 1, 2 and 4 exist for: a verified `WK` is trusted by definition of holding the link, and the pre-image plus undo is the owner's recourse.

The owner's `.md` on disk is the merge target and stays plain Markdown throughout. No recipient text arrives as anything but note content in a note. Frontmatter merges key by key (§3 rule 4, gate 5 above excepted), inside the encrypted blob. The note is matched to the share by its `id:` (§2.6), so a rename does not break the tie; the file name in the manifest is display only.

### 4.2 The AI never writes text

Recipient edits are human edits. They travel the human path: a person typed them in the editor, block by block. Nothing in this spec gives the AI a path into a shared note, a recipient session, or an owner's file:

- The web recipient session runs the same `delu-ai` code, makes no reads until the recipient connects a provider, and has no API returning replacement text (Constitution Article 5). A recipient who adds their own key in the browser gets margin notes locally. Those notes are not synced by the share (annotations are out of v1 scope, §1.6), and they cannot write into the shared note.
- The merge code takes note text from devices, never from a model. There is no new API that returns text for a note.
- A recipient's margin notes, if they save a copy (§1.2), stay in their copy. The owner's file receives only what a person typed into the note.

### 4.3 Attribution without accounts

| What | How it works |
|---|---|
| Author label | First edit from a browser session prompts once: "Your name for edits to this note", default "Guest editor". Stored in that browser's OPFS, shown as `by` inside every encrypted manifest (§2.6). The owner sees it in version history and conflict callouts ("Other device" becomes the label). |
| Cryptographic identity | `wk` fingerprint (§2.6) distinguishes edit links even if two editors pick the same label, and distinguishes link edits from owner edits (`OK` fingerprint). Fingerprints are pseudonyms, not identities. There is no email, no account, nothing to join up with another service. |
| Honesty limit | Labels are self-asserted. Anyone with an edit link can type any label. The owner trusts the link, not the label, and revokes the link (§7) when trust ends. Copy in the version history says "label" where it matters. |
| Readers | A read link leaves no trace the owner can see. There is no "last opened" in v1 (Later, §10): the public record has no such field, showing opens to every holder would need an access log, and reading is anonymous to the owner by design. |

## 5. Server and hosting

### 5.1 Shape: same core as Delu Sync, one object per share

Shares reuse the deploy doc's decision (§8 there): one Rust handler core, two thin adapters, one conformance suite. The core gains a share namespace beside the vault namespace, over the same `Store` trait pattern (in-memory impl for CI, SQLite-plus-filesystem for the self-hosted `axum` binary, Durable Object plus R2 for the hosted Worker).

Hosted shape, per share:

- **Worker** (`workers-rs`): routing, CORS preflight for the `fetch` client (signature auth means `Access-Control-Allow-Origin: *` carries no ambient authority, sync-protocol §7.5), streaming bodies.
- **Durable Object per share** (SQLite): share record, sequence log, authorisation, revocation and expiry state. One object per share is the natural serialiser, as one per vault is in the deploy doc §3. A share's traffic is far below a vault's, so object limits are not a discussion.
- **R2**: envelopes at `{share_id}/{blob_id}`, one write per random id (conditional put, sync-protocol §7.5), egress free.
- **Creation gate**: the same v1 gate as vaults (deploy doc §3): creation only with the operator's shared creation secret, or closed after the first share/vault. Throttling machinery (per-IP creation limits, spending limits) is Later with quotas (§10), on the owner's Free account first.

Self-hosted: the same core in the `axum` binary, `shares` rows in `meta.db`, blob files under `data/blobs/<share_id>/`. Fresh installs start with signup closed or token-only, same bootstrap as §6 of the deploy doc. A self-hosted operator serves the web build themselves (§6.2), typically same-origin with the share server.

### 5.2 Endpoints

Base URL is the server named in the link (`h`, §2.4) or the hosted default. Error shape is the §7.5 shape: `{"error":{"code":"…","message":"…"}}`. Signing reuses the §7.5 canonical string and headers (`X-Delu-Device` carries the `WK` or `OK` fingerprint). Every signature failure is `401`/`403` with a code; clients never retry those.

| Call | Auth | Meaning |
|---|---|---|
| `POST /v1/shares` | Creator's `OK` signature over the body; v1 creation gate (§5.1) | Create a share. Body: `{share_id, ok_pub, wk_pub (null for read-only at creation), epoch, expires_at (null or ms; edit links are created with 30 days by default, §1.1)}`. `201`; `409 share_exists` |
| `GET /v1/shares/{id}` | None | Public record: `{epoch, wk_fp (or null), expires_at, head_seq}`. Recipient epoch check (§2.6) and owner shares list read this. No secrets exist to leak. |
| `GET /v1/shares/{id}/changes?since=&limit=` | None (rate-limited, §5.4) | Sequenced feed, same cursor rules as §7.4 (`limit` ≤ 500). `410 share_expired` / `410 share_gone` after expiry, revocation, or purge |
| `GET /v1/shares/{id}/blobs/{blob_id}` | None (rate-limited) | One envelope. `404 not_found`, `410 gone` after purge |
| `PUT /v1/shares/{id}/blobs/{blob_id}` | `WK` signature, or `OK` signature | Store one envelope (≤ 2 MiB). Authorise first, write second (conditional put, sync-protocol §7.5). Create-only and idempotent: same id + same declared hash `200`, existing id `409 blob_conflict`, oversize `413 too_large`. A read link holds no signing key — and even a version a hostile server slips past this endpoint fails the owner's local inner-signature check (§§2.2, 4.1) |
| `PATCH /v1/shares/{id}` | `OK` signature only | Admin change: set a new `wk_pub` or null (revoke or reissue edit access), set or clear `expires_at`, bump `epoch` in step with a `CK` rotation (§7). Body is signed |
| `DELETE /v1/shares/{id}` | `OK` signature only | Delete the share: soft-delete now, hard purge after 7 days (§7) |

There is no nudge socket for shares in v1. Recipients and owners pull on sync-round triggers (§3.1). The seam is the same signed-upgrade shape as §7.5 if a later slice wants it.

Reads are unauthenticated by design, and §5.4 is honest about what that costs. `share_id` is 128 bits of randomness. Fetching ciphertext without `CK` yields nothing usable (§2.7). The record endpoint exposes epoch and write fingerprint, which are public values in the same sense device public keys are in §7.1: pseudonyms, accepted.

### 5.3 What the server sees

| Metadata | Limit |
|---|---|
| Ciphertext, padded to 16 KiB buckets (1 MiB chunks above) | Same envelope rules as §7.3. Exact note length hidden inside a bucket; chunk count visible for large notes |
| `share_id`, `WK_pub`, `OK_pub`, fingerprints, epoch, expiry | Accepted. Routing and auth need them. No email, no account, nothing linkable to a person |
| Times and counts: PUTs, GETs, changes polls per share | Accepted. Sync-round batching (never per keystroke) keeps counts coarse. A public link's fetch count is visible to the operator; the owner sees no open times in v1 (§4.3) |
| Client IPs, on unauthenticated reads | Accepted and stated in copy. Hashed into a daily-rotated abuse bucket, as in deploy doc §9. No IP logs beyond that |
| Note name, note text, labels, annotation anything | Never sent. All inside encrypted envelopes (§2.6) |

Server logs follow deploy doc §9: method, path shape with ids redacted to a short hash, status, latency. No bodies, no signatures, ever.

### 5.4 Abuse: a public link is a public endpoint

A share link posted in public will be fetched by crawlers and worse. Rate limits are per share and per IP (hosted defaults; self-hosted operators configure the same knobs):

| Limit | Hosted default | Code when hit |
|---|---|---|
| Share creation | Closed or operator-secret gated in v1 (per-IP throttle machinery is Later) | `403 creation_closed` |
| PUT rate (signed) | 120/min per share | `429 rate_limited` + `Retry-After` |
| GET blob rate | 600/min per share and 120/min per IP per share | `429 rate_limited` |
| Changes poll | 60/min per share and 60/min per IP per share | `429 rate_limited` |
| Storage per share *(Later, with quotas)* | 16 MiB of envelopes hosted; 64 MiB default self-hosted (derivation below) | `429 quota_exceeded` on PUT when shipped; reads continue |

Derivation (for Later): 16 MiB hosted covers a 1 MiB note chunked, its manifest chain, and retained superseded versions between GC runs (§7) with an order of magnitude to spare for a text note. Storage at a full quota costs under a third of a cent per month in R2 (§5.5), so the quota's job is abuse containment, not revenue. The PUT ceiling matches vaults (§7.5) because a share round is two PUTs.

No bot challenge (CAPTCHA-style) guards reads. An interactive challenge would break the no-account link flow, cannot run inside the wasm `fetch` path cleanly, and would train users to expect walls on encrypted links. Entropy (§2.1), rate limits and the v1 creation gate bound the damage instead; quotas and the account spending limit (deploy doc §4) join them Later. If a hosted deployment is hammered through one share, the operator lever is revoking that share's reads (§7) after warning the owner, which costs the attacker nothing gained: ciphertext only.

### 5.5 Cost on Cloudflare, with a sharing estimate

Rates and plan shape are the deploy doc §4 figures (checked 11 Dec 2026): Workers Paid $5/month base, R2 Class A (PUT) $4.50/M after 1M free, Class B (GET) $0.36/M after 10M free, egress $0, storage $0.0185/GB-month. Nothing new is priced here; the workload shrinks.

Sharing workload assumption, stated so it can be argued with: one active share is one note, 20 edit rounds a month (each 1 note PUT + 1 manifest PUT), 100 opens a month (each: 1 changes poll + manifest and note GETs, rounded to 3 GETs). Per share per month: **40 PUTs, 300 GETs, about 400 API requests**, retained storage about 100 KB with history headroom (a 16 KiB-padded note plus a manifest chain under GC). A typical note is 3 to 10 KB (demo essays run 2.7 to 5.5 KB; the deploy doc's reference library averages 10 KB per note), so padding, not text, sets the byte count.

| Scale | PUTs/mo | GETs/mo | Requests/mo | Estimated total/mo | Per share |
|---|---|---|---|---|---|
| 1,000 shares | 40,000 | 300,000 | 400,000 | $5 (Paid base; all usage inside included allowances) | 0.5¢, falling |
| 100,000 shares | 4M | 30M | 40M | about $35 to $45 (R2 Class A about $14, Class B about $7, Worker requests about $9, base $5, DO and storage the rest) | about 0.04¢ |

Marginal cost per added share at scale is under a tenth of a cent per month, roughly 70 times cheaper than a reference vault (2.8¢, deploy doc §4), because a share moves 40 PUTs a month against a vault's 3,900. R2 Class A still dominates, for the same reason. Blob packing (deploy doc §4, "the lever") would cut it further and stays a later revision for shares too.

Free-tier fit: the account-wide free allowances bind in this order for shares: Workers Free requests (100,000/day) at about 7,500 shares (400 requests each per month), then R2 Class A (1M/month) at 25,000 shares, then R2 storage (10 GB-month) at about 100,000 shares. The Paid $5 base removes the question at any plausible beta size, which is the deploy doc's position for a hosted offer. Position, restated for shares: free on the owner's Free account in v1 (deploy doc §11 Q1); payment would be an account, and sharing has none.

### 5.6 Hosted host naming

No shipped build names a hosted share host until the owner picks the hostname and signs the `docs/architecture/network.md` and `cicd/network-allowlist.txt` rows, with the CSP row in `platforms/web/index.html` changing in the same commit (§6.2). That is Constitution Article 6, the deploy doc §11 Q4 decision (Later; hosted-beta slice there). A user-typed self-hosted URL in a link needs no row, exactly as user-typed git remotes do not — the owner's own Worker URL is such a typed URL in v1. Slices in §8 run against the in-memory store and loopback only; nothing here deploys beyond the owner's own account.

## 6. The web recipient path

### 6.1 One shell, one app

The recipient loads the existing web build. `platforms/web/index.html` is served for `/s/<share_id>` (static-host SPA fallback; Cloudflare Pages returns `index.html` for unknown paths under the `_headers` rules). The shell then routes inside wasm: path matches `/s/<token>`, fragment present, so open share mode instead of the library. No second renderer, no static HTML reader. A static reader would be a second app to keep honest, and it would still need the crypto and the editor for edit links.

Load order for a share open:

1. HTML + JS glue (no-cache, per `platforms/web/_headers`).
2. Wasm (content-hashed, cacheable forever, per the same file).
3. Fragment read once, scrubbed by `history.replaceState` to `/s/<share_id>` (before any fetch, so no request URL ever contains key material; the fragment never reaches a server in any case).
4. `GET /v1/shares/{id}` (epoch check), changes poll, blob GETs from the share server origin (§6.2).
5. Decrypt in wasm, open the note read-only or editable by capability. Status text ("Opening shared note…", then counts) updates at most once a second. No spinner loop (Constitution Articles 2 and 4).

### 6.2 CSP and allowlist rows

The share page runs under the existing shell CSP. Two rows change when a hosted share host is named, both in that same commit, with a `network.md` row per Constitution Article 6:

- `connect-src` in `platforms/web/index.html` gains the hosted share/sync origin. **No wildcard.** `connect-src https:` would let any shipped code call any host and breaks the allowlist boundary (Article 6, principle 4). A self-hosted recipient opens the link on the origin that serves their own web build, and the operator aligns that origin with the share server (same origin, or a reverse proxy in front of both), so `'self'` covers self-hosting with no CSP widening. The `h` field (§2.4) may name a different https origin only when that origin is already in `connect-src` (hosted) or is `'self'` (self-hosted); otherwise the app refuses with a plain sentence rather than a silent blocked fetch.
- `cicd/network-allowlist.txt` gains the hosted origin.

Unchanged and relied on: `frame-ancestors 'none'` and `Referrer-Policy: no-referrer` from `_headers` apply to `/s/…` via the `/*` block. The document title on the share route stays the generic shell title. No note title, name, or text enters a URL, title, log line, or request header (Article 6, rule 9). The share path carries `share_id` only.

### 6.3 Size and first-load budget

No new shell means no new download beyond the crypto and share client inside the existing wasm. Budgets are the measured guardrails (Constitution Article 1): web folder at most 35 MB, wasm at most 30 MB, compressed download 9 to 16 MB (measured 9.3 MB brotli). The share slices (§8) record their wasm delta against those numbers and investigate any trip, per Article 1 rules. `delu-crypt` is the main addition; its cost is measured in deploy slice 1 before share code lands on it.

First-load honesty: a first-time recipient downloads the whole app (about 9 MB compressed) before reading one note. On a 10 Mbit/s link that is roughly 8 seconds to shell, then one manifest and one note fetch. There is no way around this in v1 without a second, smaller reader, rejected in §6.1. Repeat opens reuse the cached content-hashed wasm; HTML and glue revalidate. No service worker caches the shell (current `platforms/web` position, `_headers` comment), and this spec does not add one.

### 6.4 Offline

- After first decrypt, the note lives in memory until the tab closes. Closing the tab loses the session, by design (§2.7). Reopening means pasting the link again.
- Edit sessions queue changes in the browser journal (OPFS) in the same shape as Delu Sync offline edits (§7.6 of sync-protocol), encrypted at rest under `WK`-signed envelopes only when uploaded. The journal holds ciphertext-bound work, never `CK` in clear on disk: `CK` stays in memory, so an offline edit session that survives a reload cannot resume without the link. That friction is stated in the UI ("Paste the link again to keep editing") rather than papered over with stored keys.
- **Save a copy** (§1.2) is the supported offline path: the recipient's own `.md` in OPFS or a folder, managed like any other note, with the usual Safari eviction caveat (BRIEF §3.3).

## 7. Deletion, revocation, rotation: exactly what happens

| Action | Signed by | Server effect | When | Undo | What it does not do |
|---|---|---|---|---|---|
| Revoke edit access | `OK` | `WK_pub` cleared or replaced (`PATCH`). Old edit links' PUTs fail `403` at once (writes check the authoritative record, no cache window) | Immediate | Issue a new edit link (new `WK`) | Does not stop reading. Does not touch copies |
| Revoke read access | `OK` | Share serves nothing: changes and blob GETs return `410 share_gone` at once. This is a full revoke, not a read/write split (§2.2) | Immediate | None for that link. A new share or `CK` rotation with fresh links (§ below) restarts access | Does not purge bytes yet (grace below), and cannot reach ciphertext or plaintext anyone already copied |
| Rotate `CK` (new epoch) | `OK` | Owner generates `CK'` (epoch + 1), re-encrypts the current note (one note, so a full sweep is one round, unlike the vault's deferred re-encryption), PUTs new blobs + manifest signed by `OK`, then `PATCH` epoch — **and deletes the old-epoch blobs in the same round, after the new manifest commits**. Reads are unauthenticated, so leaving old-epoch blobs server-side would let an old-link holder fetch and read every pre-rotation version forever. Old-link holders comparing epochs get "This link was rotated" (§2.6) | One round | Old `CK` is dead for new blobs | Does not unread old ciphertext copies anyone already downloaded |
| Set or extend expiry | `OK` | `expires_at` updated. Servers stop serving at expiry with `410 share_expired` | Immediate record change; serving stops at the timestamp | Extend before purge (§5 grace) | — |
| Delete share | `OK` | Soft-delete now: every call `410` except a signed `PATCH`/`DELETE` no-op. Hard purge (blobs, DO rows, sequence log physically removed) after the 7-day grace, driven by alarm/sweep, same schedule as vault deletion (§7.5) | Soft now, purge day 7 | Within grace: an `OK`-signed cancel (a `PATCH` clearing the flag) restores serving. After purge: never, by anyone | Backups, when they ship (Later, deploy doc §9), drop the share within one backup cycle; until then there is no backup copy to drop |
| Owner deletes the note locally | — | Nothing server-side. The share keeps serving the last version | — | — | The share sheet warns at note-delete time when the note has an active share: "This note is shared. Deleting your copy does not stop the link. [Delete share too] [Keep share]" |
| Owner deletes the Delu Sync vault | Vault `admin` | Vault gone per §7.5, secret bundles with it. **Shares are unaffected as server objects**: they are independent, with their own `OK` keys; each device's own `SecretStore` share copies remain until the share itself is deleted | — | — | The vault-delete sheet lists live shares and offers "Delete all my shares too" (needs the device copies, §2.3). No silent survivors, no silent cascade |
| Recipient deletes their saved copy | — | Nothing. Their copy was always theirs to delete | — | — | The owner's note and the share are untouched |

Exact copy for the destructive actions (deploy §7.7 voice: named host, named data, one decision):

> **Revoke this link**
> {host} stops serving this link straight away. People who already copied the note keep their copy. Revoking can't take that back.
> [Revoke link] [Cancel]

> **Delete this share**
> This permanently deletes the shared copy on {host} within 7 days. You can cancel any time before the purge. After that it cannot be undone or recovered, by us either. Your note on this device is not deleted.
> [Delete share] [Cancel]

A malicious server can refuse all of this. The guarantee is that an honest conformant server purges on this schedule, and the copy never says more (sync-protocol §7.5).

## 8. Slices, acceptance tests, effort

Dependencies: SH1 needs deploy slice 1 (`delu-crypt`). SH2 extends deploy slice 2 (server core + conformance). SH3 needs the merge code that already exists (`delu-sync` §§3 to 4) and the client envelope path from SH1; **read links ship first** (SH2 + the read half of SH3/SH4), and **edit links ship only after SH3's §4.1 gate tests pass** (deploy doc §10). SH4 needs the web shell routing. Nothing here needs the full vault client (deploy slice 4), because a share is one note. Every test runs with no real network: in-memory store behind a fake `HttpClient`, loopback `oneshot` only where an HTTP stack itself is under test, and the Orca browser for the manual web checks (repo rule).

| Slice | Work | Acceptance (all must pass) |
|---|---|---|
| **SH1. `delu-crypt` share types** | Share envelope (`kind` 1/2), capability types (§2.2), link bundle encode/decode, inner manifest signature (§2.6), test vectors | Vectors pass native + wasm32; wrong-key, tamper, transplant, wrong-epoch, and forged-inner-signature vectors fail closed; a `ShareReadCap` cannot call `sign_write` (type-level, plus a runtime test that a read bundle PUT is refused by the fake client, and a forged manifest is refused by the owner-side verifier); `cargo xtask core-wasm build` clean; `cargo deny check` clean; wasm delta recorded against Article 1 |
| **SH2. Server core: share endpoints** | Share namespace in the handler core (§5.2) + conformance scenarios added to the deploy suite | Green against the in-memory store in CI: create (incl. creation-gate refusal), public record, PUT/GET round-trip, idempotent re-PUT, `409` on id reuse, unsigned and read-scope PUTs refused (`wrong_scope`/`bad_signature`), revoked-`WK` write refused at once, oversize `413`, expiry `410`, soft-delete then purge timing, cursor paging |
| **SH3. Owner client** | Share sheet (§1.1 copy verbatim in substance), one-note upload round, shares list, revoke/rotate/expiry actions, attachment warning; **read links first**, then edit-link merge behind §4.1's five gates | Two simulated devices (owner + editor over the fake server) converge through: recipient edit with no local change, concurrent edits (callout + labelled conflict copy), edit-vs-owner-delete, kill-and-resume mid-round; **an unverified-signature version is held as a conflict copy and never applied**; a verified edit shows "Edited by {label}" with undo restoring the 30-day pre-image; recipient edits to `id:`/relation keys are ignored; manifest carries file name only (asserted over recorded requests); no key bytes in any log (asserted over `RecordingHttp` output); link round-trip (create, parse, open) for read and edit bundles. **Edit links do not ship until these gate tests pass** |
| **SH4. Recipient web path** | `/s/…` shell routing, hash scrub (§6.1), read-only and edit openings, save-a-copy, `delu://` button (§1.4), CSP row for the hosted origin placeholder `{host}` until named (§5.6) | Web build opens read and edit links against the fake server in the Orca browser (manual, recorded at 1440 and 390): scrub leaves no fragment in the address bar, reload without the link shows the paste prompt, read-only UI has no edit controls, `document.title` stays generic, no request URL or header contains key material; size gate unchanged green |
| **SH5. Hardening** | Rate limits and creation gate for shares (§5.4), expiry enforcement, `CK` rotation sweep incl. old-epoch blob deletion, vault-delete share listing (§7) | Abuse scenarios in the conformance suite (creation-gate refusal, public-link GET flood per IP) hit the §5.4 codes; expired share serves nothing within one request of the timestamp; rotation makes old-link decrypt fail closed, new links work, and old-epoch blobs return `404` after the rotation round |
| **SH6. Later, own spec each** | Folder shares (§1.6), local attachment inclusion, annotation sharing opt-in, share nudge socket, model-C transport (§3.3), https app-link opening (§1.4), passphrase links (§2.5), share "last opened" (§4.3) | Each needs its own spec revision and consent copy. None is a silent extension of v1 |

Effort, as planning guesses relative to deploy doc slices: SH1 is small beside deploy slice 1 (types and vectors over existing envelope code). SH2 is about a third of deploy slice 2. SH3 is the largest share slice (UI copy, client round, state) but far smaller than deploy slice 4, because there is one note and no pairing. SH4 is small-to-medium and mostly shell routing. SH5 is small. Total sharing work is roughly two deploy slices. These estimates assume Delu Sync slices 1 and 2 land first; sharing does not pull the vault client forward.

Non-goals for v1, explicit: accounts or recipient identity, server-readable notes (§9), folder shares, comments or presence, live co-editing, passphrase links (§2.5), view analytics of any kind including last-opened, recipient delivery receipts.

## 9. Seam for a server-readable mode (not designed)

A future per-note server-readable mode may come later (owner, 11 Dec 2026). V1 leaves exactly three seams and no more:

- Envelope `kind` byte `3` is reserved and rejected by v1 clients and servers.
- The share record carries no mode field in v1. Creation bodies (§5.2) with an unknown `mode` field fail closed rather than being stored and half-honoured.
- Consent copy (§7) is written for ciphertext-only storage. A server-readable mode would need its own copy, its own opt-in per note, and a threat-model revision of sync-protocol §7.1. It must never arrive as a side effect of choosing a sync transport (delu-sync-options Q2).

## 10. Decisions (owner, 11 Dec 2026 — these were Q1–Q5)

**Q1. Model A now; read links first.** Edit links only after §4.1's safeguards (inner signature verified locally, 30-day pre-image, "Edited by" notice with undo) are built and tested (§3.3). Model C remains a later revision gated on its spike; links survive the transport change.

**Q2. One note in v1.** Folders are a named Later slice (§1.6, SH6); the record's `kind` byte leaves the door open.

**Q3. No passphrase on share links in v1.** The Later design (§2.5) uses a generated four-word passphrase with `h`/`id`/`e` bound as AAD, if it ever ships.

**Q4. Expiry defaults: read links never, edit links 30 days.** The picker offers 7/30/never for both, with a warning on never-for-edit (§1.1). On a session-only key store the defaults tighten further (§2.3). Revocation remains the immediate stop (§7).

**Q5. Recipient edits auto-merge conditionally.** Auto-merge only through §4.1's five gates (verify, pre-image, merge, notice-with-undo, Delu-owned keys ignored). Anything unverified is held as a conflict copy for the owner to inspect, never applied. An approval inbox ("propose changes") stays a named Later slice if real usage asks for it.

Hosted pricing/hostname for shares follow deploy doc §11 Q1/Q4: owner's Free account in v1; hostname Later at the hosted-beta slice (§5.6).

## Sources

- [sync-protocol.md §7](../sync-protocol.md): envelopes, signing, deletion schedule, threat model, crate facts (§7.3 table reused in §2.9).
- [delu-sync-deploy.md](delu-sync-deploy.md): hosting shape, conformance-suite approach, Cloudflare rates and free-tier ceilings (§4), slices 0 to 7 (§10), decisions (§11).
- [delu-sync-options.html](delu-sync-options.html): model A versus C evidence (§§3.1, 3.3), cost shape comparison (§5), open questions Q1 to Q6.
- [BRIEF.md](../BRIEF.md): Promise 5 (no account), §4.4 (sync stages, CRDT only if needed), §3.3 (web build limits).
- [CONSTITUTION.md](../../../CONSTITUTION.md): Article 1 size guardrails, Article 2 power rules, Article 5 (AI never writes text), Article 6 (privacy rules 3, 4, 6, 9).
- [network.md](../../architecture/network.md) and `platforms/web/_headers`, `platforms/web/index.html`: CSP, referrer, and caching positions §6 relies on.
- `deny.toml`: licence allowlist (MIT, Apache-2.0, BSD-3-Clause among others).

*This spec specifies sharing. It builds and deploys nothing. Sharing slices (§8) start only when their Delu Sync dependencies land per the deploy doc order.*
