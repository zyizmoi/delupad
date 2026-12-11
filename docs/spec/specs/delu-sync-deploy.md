# Delu Sync: hosting and deployment

*Status: specified, not built. Revised 11 Dec 2026 after the review: the hosted target is the owner's existing Cloudflare **Free** account (decision, §11 Q1), and slice 0 is now a throwaway Worker deployed there to measure it — that spike runs on branch `zyizmoi/sync-slice0` and this spec does not edit its files. Numbers corrected (DO SQLite row writes priced, change-log growth, stored bytes, history growth ~2 MiB/day, first-sync time at the PUT limit). v1 is cut to one person: no nudge socket, no read cache, no change-log pruning, no garbage collection build, no rotation screens, no self-host packaging, no backups (§10 lists Later vs must-stay). The protocol, crypto and client behaviour are in [sync-protocol.md §7](../sync-protocol.md). This document answers the owner's two questions — how Delu Sync is deployed, and whether Cloudflare Workers and its ecosystem work — with current limits and prices checked 11 Dec 2026. A hosted offer to other people needs the owner's OK and, before any shipped build names a hosted host, a row in `docs/architecture/network.md` and `cicd/network-allowlist.txt` (Constitution Article 6). The owner's own account and Worker URL need neither: clients treat a typed URL as a self-hosted server.*

---

## 1. The answer in brief

**Cloudflare works, unchanged, for the hosted service, on the Free plan.** One Worker (Rust, `workers-rs`) fronts the API; one Durable Object per vault (SQLite-backed) authorises every call and owns sequencing and device records; R2 holds the encrypted blobs. Every platform limit the protocol touches sits far from one person's use (§3), egress is free, and the marginal cost is about **2.8 US cents per vault per month** at reference-library activity (§4) — roughly **$20/month at 1,000 vaults, $241 at 10,000, $2,830 at 100,000**, dominated by one line item (R2 `PUT` operations) that a later protocol revision can shrink (§4, "the lever"). For the owner alone the Free allowances are not a constraint at all: about 280 Worker requests and 130 SQLite rows written a day against 100,000 a day. What slice 0 must still prove is CPU (§10).

**Recommendation: build one Rust server core with two thin adapters kept** — a `workers-rs` Worker for hosting (Durable Objects + R2) now, and the `axum` self-host adapter retained where it is cheap, with **self-host packaging (Docker image, Caddy example, systemd unit) deferred to Later** (§10) — over a shared, network-free handler core, with one conformance suite that must pass against an in-memory store in CI, against the `axum` server, and against the Worker. A TypeScript Worker sharing only the protocol was considered and rejected (§8): it would mean two implementations of sequencing/auth/rate limits to keep honest, while the crypto and merge code is already Rust and must compile to wasm for the client anyway.

**Self-hosting is the same protocol, the same tests, zero Cloudflare.** One static-ish binary, one data directory, one config file (§6). Anyone who can run the binary can run a conformant server; clients only ever speak the protocol in sync-protocol.md §7.5. Turning that binary into a packaged install (image, proxy example, service unit, signup-token bootstrap story) is Later (§10); the adapter itself stays so the core never drifts into a Cloudflare-only shape.

---

## 2. Workload model (every number below derives from this)

Reference vault, fixed by the task: **2,000 notes, 20 MB of files, 200 edits/day**, two enrolled devices. Client behaviour comes from sync-protocol.md §7.6 (120 s edit debounce, manifest per sync session, pull on start/focus/background/quit — no nudge socket in v1):

| Quantity | Assumption | Per vault / month |
|---|---|---|
| Data blob PUTs | 200 edits/day collapse into ~100 changed files/day by the debounce (several edits to one note between sessions upload once) | 3,000 |
| Manifest PUTs | ~30 sync sessions/day | 900 |
| **Total PUTs (R2 Class A, change-log entries)** | | **3,900** |
| Blob GETs (peer device catches up; manifests + data) | Second device downloads what the first put | 3,900 |
| Changes polls | Foreground/background rounds + post-push verify | 600 |
| Misc (enrol, pair polls, HEAD) | | ~100 |
| **Worker requests** | | **~8,500** |
| Worker CPU | 3 ms/request average (Ed25519 verify + SHA-256 of ≤1 MiB bodies + routing; Cloudflare's own average Worker is 2.2 ms, heavier auth/parse workloads 10–20 ms — limits doc). The body hash is checked by the store's `sha256` option, not recomputed in wasm (sync-protocol §7.5); §10 slice 0 measures the real number on the deployed Free Worker | 25,500 CPU-ms |
| Durable Object requests | In v1 **every** call goes through the vault object (authorise-first, no Worker-side read cache — sync-protocol §§7.5, 7.8), so DO requests equal Worker requests | ~8,500 |
| DO duration | ~10 ms active per request × 8,500 = 85 s; billed at the 128 MB allocation = 10.6 GB-s | 10.6 GB-s |
| DO SQLite rows written | One change-log row per PUT (3,900), plus index/admin rows (device records, per-device replay counters for admin calls only — sync-protocol §7.5). No per-call nonce rows in v1 | ~3,900 + small |
| Stored bytes | 2,000 notes padded to 16 KiB are **31 MiB** before any history (a 20 MB library of small notes does not store as 20 MB). The §4 cost rows use 40 MB/vault as a round allowance for current-plus-retained bytes | ~31 MiB current |
| Change-log storage | **Unpruned in v1** (sync-protocol §7.4): 3,900 rows/month × ~120 B ≈ 0.47 MB/month growth, ≈47,000 rows and 5.6 MB after a year; §4's storage rows assume ~4.2 MB/vault retained (about nine months in) | grows ~0.47 MB/mo |
| History growth | 100 data blobs + 30 manifests a day, each at least 16 KiB padded: **~2 MiB/day** of superseded bytes until client-driven collection ships (Later, §9). The 256 MiB figure kept for Later quotas fills in about 3.5 months at reference activity if collection never runs | ~2 MiB/day |

Sensitivity: if edits never collapse (200 distinct PUTs/day), PUT-derived lines roughly double and the marginal cost rises to roughly 5–6 cents/vault/month. If a third device enrols, GET lines grow, not PUT lines. The model is deliberately mid-range; §4 shows the range, and slice 0 (§10, deployed on the Free account) replaces the CPU guess with a measurement before slice 5 builds the Worker adapter.

---

## 3. Cloudflare design and fit against current limits

```mermaid
flowchart TB
  subgraph CF["Cloudflare account (owner's Free plan; a hosted offer to others needs owner's OK, §10 slice 7)"]
    W["Worker (workers-rs, Rust)<br/>routing · CORS · streaming · authorise-first hand-off"]
    DO["Durable Object per vault (SQLite)<br/>authorisation · device records · sequence log · rate counters"]
    R2[("R2 bucket<br/>envelopes at {vault_id}/{blob_id}<br/>conditional put + sha256 option")]
    W -->|every call: verify declared hash, scope, limits| DO
    DO -->|authorised: conditional put| R2
    W -->|authorised reads| R2
  end
  C1["Desktop / Android / web client (wasm-safe Rust)"] -->|"signed HTTPS, fetch"</br> W
```

Request walk (v1): the Worker routes the call to the vault object **before any blob bytes are written or read beyond routing**. The object verifies the signature over the client-declared body hash, checks scope and rate limits, and only then — for a PUT — conditional-puts to R2 (`onlyIf` etag-does-not-match `*`, `sha256` = declared hash), so the store rejects an existing key and a mismatched body itself; the sequence row is appended by the same object. A GET is authorised by the object, then streamed R2→client. There is no Worker-side read cache in v1 (Later, §10), so DO requests equal Worker requests (§2) — the honest price of authorise-first for one person, and removable at scale later without protocol change. The per-object soft limit (~1,000 req/s) is irrelevant at per-vault rates. Vault creation needs no gate object in v1: the Worker accepts it only with the operator's shared creation secret or not at all once the first vault exists; a creation throttle/gate object joins the Later list with quotas (§10).

**Limits, checked 11 Dec 2026** (official docs; URLs in §12):

| Limit (source) | Value | Delu Sync need | Fit |
|---|---|---|---|
| Worker request body (Free/Pro zone) | 100 MB | ≤2 MiB data, ≤16 MiB manifest envelopes | 6–50× headroom |
| Worker memory per isolate | 128 MB | Stream bodies; largest staging is one padded envelope (16 MiB max) | Fits with streaming; buffering whole manifests would still fit, large-file buffering must not happen (chunks are 1 MiB) |
| CPU per invocation, Free / Paid | 10 ms / 30 s default, configurable to 5 min ("some built-in flexibility" for infrequent overruns) | Sig-verify + route; body hashing sits in R2's `sha256` option (sync-protocol §7.5), removing SHA-256-of-body from wasm. Slice 0 (deployed, §10) measures a 1 MiB PUT end to end | **The one open risk.** Free is the decision (§11 Q1); slice 0's measurement decides whether the payload shape (chunk size, hashing) must change |
| Worker requests, Free | 100,000/day | 8,500/vault/month ≈ 283/day | ~350 vaults before the free ceiling (one owner: nowhere near) |
| DO requests/duration/storage, Free | 100,000 requests/day, 13,000 GB-s/day, 5 GB total SQLite storage across the account; SQLite-backed objects only | Requests ~8,500/vault/month through the object; change log grows ~0.47 MB/month unpruned | One person's vaults fit trivially; the 5 GB account cap is the first wall at scale (Later pruning, §10) |
| DO storage per object (SQLite) | 10 GB per object on **both** plans (Free adds the 5 GB *account* cap above) | Change log ~5.6 MB after a year unpruned; device rows negligible | Fits for years per vault |
| DO key+value / row size (SQLite) | 8 MB | Rows are ids+counters (~120 B); blobs never enter the object | Fits |
| DO CPU per request | Limits page: 30 s default; whether Free objects get 10 ms is unstated | Append + authorise: microseconds-to-ms of SQL. **Slice 0 measures which limit a Free object gets** | Open until slice 0 reports |
| DO WebSocket hibernation | Hibernation API exists in workers-rs 0.9 (`accept_web_socket` et al.); behaviour unproven | **Not used in v1** (no nudge socket, §10) | Later — dropped from slice 0's must-prove list |
| R2 object / upload (single-part) | 5 TiB object; 5 GiB single-part upload | ≤2 MiB data / ≤16 MiB manifest envelopes; conditional put proved by slice 0 | Fits trivially |
| R2 egress | Free, all storage classes | Sync is download-heavy on the peer device | The structural advantage over per-GB egress pricing elsewhere |
| R2 concurrent writes per key | 1/s per key | Keys are unique random ids; one write ever per key (conditional put enforces it) | Fits by construction |
| D1 (considered, §5) | 10 GB/DB (Paid), 2 MB max row, 500 MB/DB on Free | Change rows would fit; blobs must not (2 MB row cap < 16 MiB manifests, and anyway wrong tool) | Rejected on roles, not size |

**Durable Objects vs D1, decided: DO SQLite per vault** (full comparison §5). The per-vault object is the natural serialiser for the sequence log (single-threaded, gap-free order with no distributed-lock code), the natural home for device records, authorisation and rate counters, and its delete-the-object lifecycle *is* vault deletion. D1 would shard by vault-hash across 10 GB databases, force a separate sequencing scheme, and add a second store to back up. D1's one advantage — cross-vault SQL queries — is precisely what this protocol forbids itself: the server must never need to ask questions across vaults.

---

## 4. Costs: the table is Paid arithmetic; the owner's account is Free

Line items (Paid plan, checked 11 Dec 2026): Workers **$5/month minimum**, includes 10M requests + $0.30 per extra million, 30M CPU-ms + $0.02 per extra million CPU-ms, no egress charge. Durable Objects: 1M requests included + $0.15/M, 400k GB-s duration included + $12.50/M GB-s (billed in 128 MB units, rounded up), SQLite rows read 25B/write 50M included then $0.001/M reads and $1/M writes, SQL storage 5 GB-month included + $0.20/GB-month. R2 Standard: storage $0.015/GB-month today, **$0.0185 from 1 Jan 2027** (existing subscriptions 15 Mar 2027 — priced at $0.0185 below), Class A (PUT) $4.50/M after 1M free, Class B (GET) $0.36/M after 10M free, egress free. Billable units round up to the next million (R2/DO docs). The $5 subscription also includes the DO/KV usage below; storage fees stack on top.

| Scale | Workers req + CPU | DO req + duration + storage + row writes | R2 storage | R2 Class A (PUTs) | R2 Class B (GETs) | **Total / month** | Per vault |
|---|---|---|---|---|---|---|---|
| **1,000 vaults** | $5.00 (8.5M req and 26M CPU-ms both inside included) | $1.20 (7.5M over → 8M × $0.15) + $0 + $0 + $0 (3.9M rows ≤ 50M included) | $0.56 (30 GB over free × $0.0185) | $13.50 (2.9M over → 3M × $4.50) | $0 (3.9M ≤ 10M free) | **≈ $20** | **2.0 ¢** |
| **10,000 vaults** | $5 + $22.50 (75M over) + $4.50 (225M CPU-ms over) | $12.60 (84M over) + $0 + $7.40 (37 GB over × $0.20) + $0 (39M rows ≤ 50M included) | $7.21 (390 GB over) | $171.00 (38M over) | $10.44 (29M over) | **≈ $241** | **2.4 ¢** |
| **100,000 vaults** | $5 + $252.00 (840M over) + $50.40 (2,520M over) | $127.35 (849M over) + $12.50 (duration rounds to 1M GB-s) + $83.00 (415 GB over × $0.20) + **$340 (340M rows over × $1/M)** | $73.81 (3,990 GB over) | $1,750.50 (389M over) | $136.80 (380M over) | **≈ $2,830** | **2.8 ¢** |

Marginal cost per added vault at scale: requests 0.26 ¢ + CPU 0.05 ¢ + DO requests 0.13 ¢ + DO duration ~0.01 ¢ + DO storage 0.08 ¢ + **SQLite rows written 0.39 ¢** (3,900 change-log rows × $1/M beyond the 50M included) + R2 storage 0.07 ¢ + **R2 Class A 1.76 ¢** + R2 Class B 0.14 ¢ ≈ **2.9 ¢/vault/month** (range §2: roughly 2–6 ¢ depending on edit collapse and measured CPU; index rows on top of the change-log row are small and unpriced here, so read 100k as "about $2,830 or more"). Egress is $0 at every scale — on a server that charges per-GB egress, the same traffic (peer downloads ≈ PUT volume) would add a second dominant line; this is the single strongest hosting argument for Cloudflare here. The earlier draft of this table omitted row-write pricing entirely ($2,431) and routed reads around the object; both corrections are in this revision.

**The lever, named honestly:** about 61% of the marginal cost is R2 Class A — one paid operation per blob PUT. Packing many small note envelopes into one PUT (an outer envelope whose plaintext is a bundle of inner envelopes) would cut PUT count several-fold. It complicates the protocol (partial failure, per-blob addressing inside bundles, collection granularity) and is therefore a stated later revision (sync-protocol §7.8), triggered when hosted volume makes the saving worth the complexity — at 100k vaults the saving is ~$1,700/month, at 1k it is ~$10. Build the simple thing first; measure.

**Free tier fit (the decision, §11 Q1).** The free allowances are *account-wide*, not per vault: R2 Class A 1M/month binds first at **~250 vaults** (3,900 PUTs each), then R2 storage 10 GB-month at ~250 vaults (40 MB each), then Workers Free 100k requests/day at ~350 vaults; DO free limits (100k requests/day, 13,000 GB-s/day, 5 million rows read and 100,000 rows written a day, 5 GB total SQLite storage) sit above those at scale but are the binding constraint for a *single* heavy vault long before any of them. For one person none of this binds: ~283 Worker requests, ~130 DO rows written and ~130 R2 PUTs a day, against 100,000/day, 100,000/day and 1M/month free. Two stated caveats ride along: R2 needs a card on file through checkout even on Free (§3), and the 10 ms Free CPU cap is slice 0's measurement question (§10) — one person fits every *counter* on the free plan, and CPU is the only open risk. Paid remains the answer for any hosted offer to other people (the $5 base removes the CPU question and every ceiling above at any plausible beta size, §10 slice 7); nobody should design *to* the free tier and then migrate under pressure, which is why the protocol's numbers above are Paid arithmetic.

**Spending guardrail (Later):** Workers and Durable Objects both support account spending limits that reject new invocations past a threshold. They join the hosted-beta slice (§10) with quotas and gating; on one person's Free account there is no bill to guard against.

---

## 5. D1 considered and rejected (the comparison behind §3's choice)

D1 is Cloudflare's serverless SQL database: rows read/written priced identically to DO SQLite ($0.001/M reads, $1/M writes beyond included 25B/50M), storage $0.75/GB-month beyond 5 GB included (DO SQL: $0.20/GB-month — D1 storage is 3.75× dearer past the free allowance), max database 10 GB paid / 500 MB free, max row/string/BLOB 2 MB, single-threaded per database. Against this protocol's needs: (1) sequencing wants a total order *per vault* — in D1 that means a global sequence table (cross-vault contention, a hot row for every PUT on Earth) or per-vault databases hashed across shards (10 GB caps force shard-count decisions at ~500k vaults, and one vault's log can never move shards); a Durable Object *is* the per-vault sequence, correctly ordered by construction. (2) Blobs cannot live in D1 rows (2 MB cap vs 16 MiB manifests) — so D1 would be a second store next to R2 anyway, holding only ids and counters, at higher storage prices than the object that also holds the sequence log. (3) Vault deletion in D1 is row surgery across shards; in DO it is `deleteAll()` plus object teardown. (4) Cross-vault SQL — D1's genuine strength — is a capability this protocol deliberately refuses itself (sync-protocol §7.1). D1 remains the right tool the day an operator wants JSONL analytics over their own metadata; it is the wrong tool for the ordering path. Nothing in the client changes either way: `Store` (§8) is the seam.

## 6. Self-hosting: one binary, SQLite, filesystem

The reference server is MIT, one Rust binary (`axum` over the shared core, §8), no account system, no telemetry, no phone-home. **Packaging is Later (§10):** the adapter and binary stay so the core is never Cloudflare-only, but the Docker image, proxy example, service unit and signup-token bootstrap story are deferred. Layout:

```text
delu-sync-server/
  config.toml            listen addr, data dir, TLS-or-proxy note, CORS origins,
                         creation gate (closed|secret|open)
  data/
    meta.db              SQLite: vaults, devices, changes (seq), replay counters, pairings
    blobs/<vault_id>/<blob_id>.blob      envelopes, as uploaded
    backups/             operator's own copies (Later, §9)
```

- **Run it (Later packaging):** `cargo run -p delu-sync-server` for development. The packaged forms — a Docker image (multi-arch, non-root, data dir as the one volume), a systemd unit, a Caddyfile example (automatic certificates, five lines; TLS terminates at the operator's reverse proxy and the binary binds loopback or a unix socket by default, or serves TLS itself with the `tls` feature) — are deferred to the Later list (§10). Nothing in the protocol depends on them.
- **Same knobs as hosted, sane defaults:** rate limits as sync-protocol §7.5, creation gate closed-or-secret by default on a fresh install (an open creation endpoint on a public IP is an abuse invitation; the first vault is created with the operator's secret). Storage quotas are a Later knob on both deployments (§10); the 2 GiB/vault figure is kept in §11 Q2 as the self-hosted Later default, not a v1 promise.
- **Same tests:** the conformance suite (§8) runs against this binary over HTTP on loopback through `tower::ServiceExt::oneshot` in CI (no sockets, no network), and a manual smoke script pushes a real two-device round trip.
- **Cost to the user:** whatever their existing always-on box or cheapest VPS costs; marginal cost of Delu Sync itself rounds to zero (the binary idles at 0, no polling). A 20 MB vault stores as ~31 MiB padded current plus retained history (§2).

## 7. Other hosting worth naming (briefly)

| Option | Shape | Verdict |
|---|---|---|
| **Hetzner-class VPS + the axum binary** | $4–6/month small VPS (operator's market price, not a quote), Caddy for TLS | The self-host path with training wheels; also a legitimate *hosted* fallback if Cloudflare terms ever move. Egress on such plans is typically bundled generously but is the operator's problem to watch |
| **Fly.io / container platforms** | Container + volume for blobs and SQLite | Works — containers are the universal solvent — but pays container/volume prices to re-learn what Durable Objects give natively (per-vault ordering, no machine to patch). Only relevant if the owner already runs things there |
| **Cloudflare Containers** (Worker-adjacent) | The axum binary in a CF Container | The escape hatch if DO ergonomics disappoints: same binary, CF edge in front. Costs container duration; not the first choice |
None of these changes the client or the protocol. That is the point of §8.

## 8. One codebase, two deployments (the decision)

**Pick: shared Rust core, two thin adapters.** Concretely:

```text
crates/delu-crypt/          envelopes, recovery slot, pairing seals/wraps, signature canon., kind/AAD registry (wasm-clean core)
crates/delu-sync/           (existing) merge rules + manifest fold + path planner (pure)
crates/delu-sync-server/    handler core: pure request→response over a Store trait
                            (vaults, devices, seq log, replay counters, pairings, blob bytes)
  src/store.rs              trait + in-memory impl (CI's fake; no sockets anywhere)
  src/http_axum.rs          adapter: rusqlite Store + filesystem BlobStore (self-host; packaging Later)
  src/http_worker.rs        adapter: DO-SQLite Store + R2 BlobStore (hosted), feature-gated
apps/delu-pad/.../delu_sync/  client engine over delu-ports (Vault/HttpClient/SecretStore)
```

- The handler core knows nothing about sockets, SQL dialects or Cloudflare APIs: it takes a parsed request (method, path, headers, body bytes) and a `Store`, and returns a response. Both adapters are translation. Sequencing, authorisation, rate limits, pairing state machines and error codes exist **once**, so hosted and self-hosted cannot drift into two protocols wearing one name.
- **Conformance suite** (the contract's teeth): a test crate of black-box protocol scenarios — create vault (incl. creation-gate refusal), PUT/GET round-trip, authorise-first refusal (bad signature writes nothing; existing key refuses even with a valid signature for different bytes), idempotent re-PUT of identical bytes, `409` on id reuse with different hash, changes cursor paging, concurrent manifests → fork merge, revoke-then-read-and-write, sealed pairing (wrong secret fails, expired session fails, forged approver signature fails), recovery (wrong recovery key fails; slot served to a `vault_id` holder enrols nobody), `clock_skew` answer shape, rate-limit and oversize codes, vault delete grace — run three ways: in-memory store (every CI push, no network), `axum` via oneshot (every CI push), Worker under Miniflare/workerd (manual + pre-deploy; Miniflare is a faithful local runtime, not a network). The client engine is tested against the in-memory store behind a fake `HttpClient` (`RecordingHttp`/`ReplayHttp` already exist in `delu-ports`), so a full two-device sync runs in CI with zero sockets. Two-device convergence against the in-memory server is on the must-stay list (sync-protocol §7.8) and is this suite's centrepiece, not an extra.
- **Why not TypeScript Worker + Rust server sharing tests:** the conformance suite would pass while the implementations silently diverge in the gaps the suite doesn't cover (replay-counter edges, rate-limit counting, error-code spelling) — and the divergence surface is exactly the security-relevant surface. The crypto (envelopes, signing) would exist twice too, while the client already forces it to exist in Rust/wasm. `workers-rs` is mature enough for this shape (Durable Objects with SQLite storage are a documented, exampled API — `#[durable_object]` + `SqlStorage`; the crate is at 0.9.x, mid-2026). The one genuine unknown left is Ed25519-verify CPU in wasm under the Free cap — slice 0 (deployed, §10) answers it with named fallbacks. WebSocket hibernation was the other former unknown; with no socket in v1 it leaves the must-prove list.
- **Toolchain honesty:** the Worker deploys with Wrangler from its crate directory (`wrangler.jsonc` beside the `workers-rs` crate) — the established path for that toolchain; resource provisioning (R2 bucket, DO migrations) is scripted and idempotent, run by the owner. This project otherwise follows the repo's CLI preference (Cloudflare `cf` CLI where it covers the operation); the Worker deploy itself is a `workers-rs` artifact and Wrangler is the tool that ships it. No credentials, tokens or account ids ever enter the repo.

## 9. Operations (hosted)

- **Logging:** off by config on the hosted Worker — `observability.logs.invocation_logs = false` in `wrangler.jsonc`, no Logpush (platform invocation logs record method and full URL, which carries the vault/blob ids sync-protocol §7.1 promises never to log). What little the server logs itself: method, path *shape* (ids redacted to a short hash), status and latency. No bodies, no signatures, no IPs beyond the hashed daily abuse bucket. Self-hosted binary defaults match.
- **Backups and restore drill (Later):** nightly export (R2 bucket copy + per-vault DO storage dump) to owner-chosen storage, 30-day retention, deleted vaults leaving backups within one cycle; quarterly restore of one vault into a scratch deployment. Neither ships in v1 for one person: each device holds the whole library in plaintext, and the server copy is the spare. When backups ship, the purge promise in sync-protocol §7.5 gains the one-cycle sentence in the same release.
- **Garbage collection (Later; rules decided now):** client-driven only — an enrolled device periodically sends an authenticated delete list of blobs unreferenced by any manifest in the last 100-manifest window; the vault object acknowledges and R2 deletes land after a 7-day delay. The server never reads manifests to decide what is referenced (sync-protocol §7.4), and a device with no local base keeps both sides rather than betting on retention. Until collection ships, history grows ~2 MiB/day at reference activity (§2) — the owner's dashboard number on a Free account, harmless for one vault for years, binding only when quotas ship with it.
- **Abuse response:** in v1 the levers are the creation gate (close it: one `403 creation_closed` stops all new vaults) and the rate limits. There is no user to ban — vaults are pseudonymous. Per-IP creation limits, quotas and spending limits join the hosted-beta slice (§10) with gating.
- **Upgrades:** Worker versions deploy atomically with rollback (Workers versions); DO migrations are additive-only (new tables/columns), matching the data-epoch discipline of VERSIONING.md — a migration that breaks an older client is a minor bump and a two-release rollout, never a flag day. The self-hosted binary upgrades by replacing the image; `meta.db` migrations run on boot and refuse newer-than-known schemas with a plain sentence.

## 10. Phased plan (slices, each independently shippable, tests before merge)

No real network in any test. "Mock server in CI" means the in-memory store + fake `HttpClient` (§8); loopback `oneshot` only where an HTTP stack itself is under test.

| Slice | Work | Acceptance (all must pass) |
|---|---|---|
| **0. Spike** (throwaway, **deployed** on the owner's Free account — branch `zyizmoi/sync-slice0`; coordinated through the coordinator, this spec edits none of its files) | `workers-rs` hello-Worker + one SQLite DO + R2 put/get with random bytes and no user data; measure from invocation logs, not locally (local workerd is not shown to enforce the production cap) | Recorded answers: (a) a 1 MiB PUT end to end stays under the Free CPU cap; (b) the same with body hashing in R2's `sha256` option instead of in wasm; (c) which CPU limit a Free Durable Object gets; (d) conditional put refuses an existing key. Numbers replace §2's guesses before slice 1 freezes formats. Hibernation is **not** a must-prove (no socket in v1). Needs the owner's OK for the deploy — given, with the Free-account decision (§11 Q1) |
| **1. `delu-crypt`** | Envelope with seal-once (`RandomSource`, no nonce argument), recovery slot + enrolment-key derivation, pairing seals/MACs + signed wrap, manual-entry PAKE (slice fixes CPace vs SPAKE2 and the crate), request-signing canon. (origin + query bound), kind/AAD registry, content-hash helpers; test vectors | Vectors pass on native + wasm32; `cargo xtask core-wasm build` clean; `cargo deny check` clean; wasm size delta recorded against the Article 1 guardrail; wrong-key, wrong pairing secret, forged approver signature, tamper and transplant vectors all fail closed. **Slice 1 can start as soon as this revision lands** |
| **2. Server core + conformance** | `delu-sync-server` handler core (v1 shape only: no nudge, no read cache, no pruning, no collection) + in-memory store; creation gate (secret or closed); the §8 scenario suite | Every §8 scenario green against the in-memory store in CI; error codes/cursor semantics exactly as sync-protocol §7.5 (suite written against the spec's tables, reviewed as such); authorise-first proven (a bad-signature PUT writes no bytes and no rows) |
| **3. Recovery + pairing** | Recovery-key creation ceremony and slot enrolment (server challenge + enrolment signature), QR pairing with sealed messages and signed wrap, manual PAKE entry, roster-writing manifests; Settings flows | Two-device pair and recover-from-empty converge in the harness; wrong recovery key and wrong pairing secret fail closed; a forged wrap signature is refused by the joiner; slot fetch by a `vault_id` holder enrols nobody. Lands **before** the web slice (finding 12) |
| **4. Client engine** | Prerequisite first: path planner as a pure function in `delu-sync`, `delu-git` calling it (existing git tests as regression). Then manifest graph fold/merge, content hashes, local base store, safe apply (hash-then-rename), seal-once journal + sealed-manifest store, sweep triggers incl. background flush (WorkManager on Android), Settings block + status/banner reuse, unknown-version push-stop | Two simulated devices (in-memory vaults + fake server) converge through: offline edits, concurrent edits (callout + copy), edit-vs-delete, typing-during-a-round (skipped path stays dirty, nothing overwritten), JSONL union with a newer-version unknown event preserved byte-for-byte, unknown manifest field preserved, unknown version stops the push, rename-duplicate-`id` case, epoch max; kill-and-resume mid-first-sync loses nothing; zero idle wake-ups proven by the debounce unit tests |
| **5. Worker adapter** | DO-SQLite + R2 adapters behind the same core on the owner's Free account; conditional put + `sha256` option; `observability.logs.invocation_logs = false`; conformance under Miniflare + deployed smoke against the real account | Conformance green under Miniflare and deployed; measured CPU/request replaces §2 (slice 0's numbers first; if production CPU misses the Free cap, the payload shape changes here, in writing, before any client ships against it) |
| **6. Web client** | OPFS state store, persistent device identity (non-extractable WebCrypto keys in IndexedDB behind the signer port), `visibilitychange`-hidden flush, re-download after browser eviction | Web build completes the slice-4 scenario set in the Orca browser (manual, recorded); a tab reload keeps one device identity with no re-enrolment; empty-OPFS start re-downloads without touching local files |
| **7. Hosted beta** *(owner's OK required; nothing before)* | Provision account resources, name the hostname, add network.md/allowlist rows, open creation beyond the owner: gate/throttle, quotas and spending limit land here (§11 Q2) | Owner sign-off recorded; §7.7 copy ships verbatim in substance; signup friction proven under a synthetic abuse run. Backups/restore drill are Later (§9) and are not a slice-7 gate for one person's account |

Slice-5 requirements carried from the slice-2 verification (2026-12-11): per-source throttling of every unauthenticated route at the adapter (the core counts only authenticated buckets and per-pairing polls); one stable `challenge_secret` across all instances (a per-instance secret would break stateless recovery challenges); a request body cap at the adapter; one transaction per `handle` call in the SQL adapters; and a purge alarm calling `purge_if_due` so elapsed deletions complete without client traffic.

Slice-5 implementation note (2026-12-11, local only — nothing deployed, no resource created): both adapters ship behind the §8 file table as features of `delu-sync-server` (core remains the default build). The axum adapter runs the in-memory store and refuses to start without `--ephemeral`, saying so in its startup line; its `challenge_secret` comes from `DELU_SYNC_CHALLENGE_SECRET` (64 hex, non-zero, never generated, never logged). The Worker adapter routes to one SQLite Durable Object per vault mirroring the `Store` trait, flushes blobs to R2 with a conditional put plus the declared-hash `sha256` check (metadata compensated on flush failure), throttles unauthenticated routes at the entry through the Rate Limiting binding keyed by source IP (per-location approximate; a per-source Durable Object is the strict-global Later), runs one transaction per `handle` call, and purges from the DO alarm. `invocation_logs = false` is in `crates/delu-sync-server/wrangler.toml`. Two acceptance items remain for the owner-approved deploy step: conformance under Miniflare and the deployed smoke (the `cf` CLI refuses automatic setup for Rust Workers and points at Wrangler, so the slice-5 dry run is bounded to the wasm32 release build plus clippy until then); the axum durable SQLite store replaces the memory store Later.

Sharing slices (sharing spec §8) hang off this plan: share crypto types extend slice 1, share endpoints extend slice 2, **read links ship first** (after slice 2), and **edit links ship only after** the sharing spec's §4.1 safeguards (inner manifest signature verified locally, 30-day pre-image, "Edited by" notice with undo) are built and tested.

Slice-4 fix revision (2026-12-11, after review): the round is a transaction with a pull commit and a push commit (sync-protocol §7.4 round-transaction subsection); deltas are relative to the snapshot a reader computes without them (merge manifests diff against the merged parents); snapshot manifests name their parents; skipped-dirty paths keep their previous base and are excluded from the round's publish; the pairing anchor seeds the rollback pin on the first round. Regression tests are the review probe scenarios p1–p7/p9 turned into harness assertions. Second re-review (same day): eight root causes (RC1–RC8), the invariants they must satisfy, the per-round memory/state-write budget at the reference library size, and the failing tests per cause are in [docs/plans/delu-sync-slice4-rootcause.md](../../plans/delu-sync-slice4-rootcause.md); §7.4 now states those invariants (snapshot as fold base, base advances only at commits, intent bound to its remote entry, hook receives the guarded bytes, one failure table, anchor persisted at enrolment).

**Adapter requirement before app wiring ships (slice-4 fix round, RC4):** the native and OPFS `Vault` adapters must override `write_if_unchanged` and `remove_if_unchanged` with atomic hash-then-rename under the editor's lock. The port's default re-read/hash/write implementation is a check-then-act window against the editor's save and is not sufficient once the app wires real folders; the engine's hook-after-guard ordering does not close that window by itself.

**Later** (each with its own spec revision; formats already carry what they need — sync-protocol §7.8): model C (CRDT operation log; reuses pairing, envelopes, server); nudge WebSocket + hibernation; key-rotation screens and flows (epoch, key chain, roster, expected-epoch `PATCH` already fixed); finer device scopes (field stays, all `admin` in v1); sign-up gating machinery (VaultFactory throttle, per-IP limits), storage quotas, spending limit; server read cache; change-log pruning (the `410` snapshot contract is fixed in sync-protocol §7.4); garbage-collection build (rules in §9; history grows ~2 MiB/day meanwhile); nightly backups + restore drill; self-host packaging (Docker, Caddy, systemd); blob packing (§4 lever), resumable chunk uploads, manifest sharding; share passphrase links and share "last opened"; hosted hostname (until slice 7).

**Must stay in v1** (not cuttable without breaking the promises): authenticated pairing; the envelope format; the required recovery key; graph merge + content hashes + safe write; local base store; seal-once write-ahead manifest; authorise-then-write conditional put; mixed-version handling; no timer at rest + flush on background; two-device convergence tests against the in-memory server (sync-protocol §7.8).
## 11. Decisions (owner, 11 Dec 2026 — these were Q1–Q4)

**Q1. Hosted pricing/plan: the owner's existing Cloudflare Free account.**
*Decided: Free, owner's account, now.* Slice 0 is deployed there measuring CPU (§10); one person fits every free counter by two orders of magnitude (§4), and CPU is the only open question slice 0 must answer. R2 still needs a card on file through checkout — stated wherever "free tier" appears. Paid ($5 base) is the answer only if a hosted offer to other people opens (slice 7), decided then with the hostname (Q4). §4's table stays Paid arithmetic because that is the honest price of the protocol at scale, whatever plan hosts the first vault.

**Q2. Quotas: deferred to Later with gating; the derivation is kept for when they ship.**
*Decided: no quota machinery in v1* — creation is closed after the first vault or secret-gated (§3), rate limits are the abuse floor (sync-protocol §7.5), and a vault's bound is the account's storage. When quotas ship (hosted-beta slice), the numbers below stand as the derivation. (20 MB text + ~100 MB attachments) × 2 history headroom ≈ 240 MB → 256 MiB hosted; 2 GiB self-hosted Later default, same derivation on the operator's disk. The 1 GiB max-file cap stays in v1 because chunk resume is Later (sync-protocol §7.4). Evidence kept from the original derivation, checked 11 Dec 2026: the demo library is 156 files / 624 KB with 2.7–5.5 KB essays, so the 2,000-note/20 MB reference model already assumes ~10 KB/note; sidecars add an estimated 10–20% inside that model; attachments dominate when present (100 phone photos ≈ 200–400 MB), which is why a text-sized quota would break exactly the users with photos; no Cloudflare limit binds at 256 MiB (DO SQLite 10 GB/object both plans, R2 5 TiB objects, body ceilings per-request); storage at a full quota costs $0.0046/month, so a quota's job is abuse containment, not revenue. History growth without collection is ~2 MiB/day (§2), which is why quotas and collection ship together later.

**Q3. Recovery: a generated recovery key, required.**
*Decided: generated 128-bit recovery key, shown once at vault creation, required* (sync-protocol §7.2). A typed passphrase is gone: it was an offline-guessing oracle at Argon2id prices and a support trap, and it made every web reload a recovery event. The slot parameters are fixed at creation and range-checked by clients (§7.2). Device-keys-only was rejected: losing two or three devices together is plausible, and then the cloud copy is permanently dark.

**Q4. Hosted hostname and operator: Later.**
*Decided: no hostname in v1.* The owner's own Worker runs on the owner's account and clients reach it as a typed server URL, which needs no network.md/allowlist row (exactly like a typed git remote). Before slice 7 (hosted beta), the owner picks the hostname (e.g. `sync.delu.pad`), and the network rows are signed in that state. `{host}` stays symbolic everywhere else.

Assumptions taken (change them here and the affected sections move): two devices per vault in the cost model; change log unpruned in v1 (pruning + quotas + collection are Later, together); hosted on the owner's Free account for v1, Paid arithmetic in §4 for scale; QR secret screen-to-camera, manual entry by PAKE; recovery (slice 3) before web (slice 6).
## 12. Sources (checked 11 Dec 2026)

Official Cloudflare documentation (limits and pricing pages are the numbers in §3–§4):

- Workers limits — <https://developers.cloudflare.com/workers/platform/limits/> (body size, CPU, memory, free-plan ceilings)
- Workers pricing — <https://developers.cloudflare.com/workers/platform/pricing/> ($5 Paid base, request/CPU rates, no egress)
- Durable Objects limits — <https://developers.cloudflare.com/durable-objects/platform/limits/> (10 GB/object, 8 MB rows, 32 MiB WebSocket messages)
- Durable Objects pricing — <https://developers.cloudflare.com/durable-objects/platform/pricing/> (request/duration/SQLite-row/storage rates, hibernation billing)
- Durable Objects WebSockets / hibernation — <https://developers.cloudflare.com/durable-objects/best-practices/websockets/>
- R2 limits — <https://developers.cloudflare.com/r2/platform/limits/> (object/upload sizes, per-key write rate)
- R2 pricing — <https://developers.cloudflare.com/r2/pricing/> (Class A/B rates, free tier, $0.0185/GB-month from Jan 2027, free egress)
- D1 limits — <https://developers.cloudflare.com/d1/platform/limits/> (10 GB/DB, 2 MB rows — the §3 rejection arithmetic)

Context7 lookups (same date): `/cloudflare/workers-rs` (Durable Objects in Rust: `#[durable_object]`, `SqlStorage`, `new_sqlite_classes` migrations — the §8 adapter shape) and the Cloudflare Workers llms index (CPU-limit configuration). Crate facts (pure-Rust/no_std, licences) from each crate's published metadata at the pinned versions in sync-protocol §7.3; `argon2`/`chacha20poly1305` are already in this tree (`crates/delu-native`).

*Numbers in §4 are arithmetic over the rates above and the §2 model — recompute, don't trust. If Cloudflare reprices, §4 and Q1 move together.*
