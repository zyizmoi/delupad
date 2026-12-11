# Delu Sync: hosting and deployment

*Status: specified, not built. The protocol, crypto and client behaviour are in [sync-protocol.md §7](../sync-protocol.md). This document answers the owner's two questions — how Delu Sync is deployed, and whether Cloudflare Workers and its ecosystem work — with current limits and prices checked 11 Dec 2026. No deployment happens from this spec: a Cloudflare deploy needs the owner's OK and, before any shipped build names a hosted host, a row in `docs/architecture/network.md` and `cicd/network-allowlist.txt` (Constitution Article 6).*

---

## 1. The answer in brief

**Cloudflare works, unchanged, for the hosted service.** One Worker (Rust, `workers-rs`) fronts the API; one Durable Object per vault (SQLite-backed) owns sequencing, device records and authorisation; R2 holds the encrypted blobs; a second, singleton Durable Object throttles vault creation. Every platform limit the protocol touches sits an order of magnitude away (§3), egress is free, and the marginal cost is about **2.4 US cents per vault per month** at reference-library activity (§4) — roughly **$20/month at 1,000 vaults, $235 at 10,000, $2,430 at 100,000**, dominated by one line item (R2 `PUT` operations) that a later protocol revision can shrink (§4, "the lever").

**Recommendation: build one Rust server core with two thin adapters** — an `axum` binary for self-hosting (SQLite + filesystem, Docker image) and a `workers-rs` Worker for hosting (Durable Objects + R2) — over a shared, network-free handler core, with one conformance suite that must pass against an in-memory store in CI, against the `axum` server, and against the Worker under Miniflare. A TypeScript Worker sharing only the protocol was considered and rejected (§8): it would mean two implementations of sequencing/auth/throttling to keep honest, while the crypto and merge code is already Rust and must compile to wasm for the client anyway.

**Self-hosting is the same protocol, the same tests, zero Cloudflare.** One static-ish binary, one data directory, one config file (§6). Anyone who can run the Docker image or the binary can run a conformant server; clients only ever speak the protocol in sync-protocol.md §7.5.

---

## 2. Workload model (every number below derives from this)

Reference vault, fixed by the task: **2,000 notes, 20 MB of files, 200 edits/day**, two enrolled devices. Client behaviour comes from sync-protocol.md §7.6 (120 s edit debounce, manifest per sync session, pull-on-foreground/nudge):

| Quantity | Assumption | Per vault / month |
|---|---|---|
| Data blob PUTs | 200 edits/day collapse into ~100 changed files/day by the debounce (several edits to one note between sessions upload once) | 3,000 |
| Manifest PUTs | ~30 sync sessions/day | 900 |
| **Total PUTs (R2 Class A, change-log entries)** | | **3,900** |
| Blob GETs (peer device catches up; manifests + data) | Second device downloads what the first put | 3,900 |
| Changes polls | Foreground + post-push verify; the nudge carries the rest | 600 |
| Misc (enrol, pair polls, HEAD) | | ~100 |
| **Worker requests** | | **~8,500** |
| Worker CPU | 3 ms/request average (Ed25519 verify + SHA-256 of ≤1 MiB bodies + routing; Cloudflare's own average Worker is 2.2 ms, heavier auth/parse workloads 10–20 ms — limits doc). Streaming keeps large PUTs near the low end; §10 slice 0 measures the real number | 25,500 CPU-ms |
| Durable Object requests | Every PUT (sequencing) + every poll goes through the vault object; blob GETs are authorised by the Worker against a ≤60 s device-list cache and stream from R2 (sync-protocol §7.5) | 4,500 |
| DO duration | ~10 ms active per request × 4,500 = 45 s; billed at the 128 MB allocation = 5.8 GB-s | 5.8 GB-s |
| DO SQLite rows written | One change-log row per PUT | 3,900 |
| Stored bytes | 20 MB current × 2 headroom for retained superseded versions between garbage collections (incl. 16 KiB padding overhead on small notes) | 40 MB |
| Change-log storage | Entries pruned after 90 days (older cursors resync from snapshot, sync-protocol §7.4): ~11,700 rows × ~120 B | ~1.4 MB/vault steady |

Sensitivity: if edits never collapse (200 distinct PUTs/day), PUT-derived lines roughly double and the marginal cost rises to ~4 cents/vault/month. If a third device enrols, GET lines grow, not PUT lines. The model is deliberately mid-range; §4 shows the range, and slice 5 (§10) replaces the CPU guess with a measurement before any hosted launch.

---

## 3. Cloudflare design and fit against current limits

```mermaid
flowchart TB
  subgraph CF["Cloudflare account (owner-operated, deploy needs owner's OK)"]
    W["Worker (workers-rs, Rust)<br/>routing · signature checks for reads · CORS · streaming"]
    DO["Durable Object per vault (SQLite)<br/>device records · sequence log · quotas · nonces · nudge sockets (hibernating)"]
    GATE["VaultFactory DO (singleton, SQLite)<br/>creation throttle · signup open/closed"]
    R2[("R2 bucket<br/>envelopes at {vault_id}/{blob_id}")]
    W -->|PUT sequencing, polls, admin| DO
    W -->|statsig reads ≤60 s cache| DO
    W -->|stream PUT/GET bodies| R2
    W -->|POST /v1/vaults only| GATE
  end
  C1["Desktop / Android / web client (wasm-safe Rust)"] -->|"signed HTTPS, fetch"</br> W
```

Request walk: a blob `PUT` streams body Worker→R2 (never buffered whole in the 128 MB isolate beyond chunk staging), then the Worker calls the vault object, which checks signature/scope/quota and appends the sequence row; the object then nudges any hibernating sockets. A blob `GET` is authorised in the Worker against the cached device list and streams R2→client. A changes poll is a sequencing read on the object. This split is why DO requests (4,500/vault/month) are half the Worker requests (8,500): the expensive-to-sequence operations pay for ordering; reads stay off the single-threaded object (soft limit ~1,000 req/s per object — irrelevant at per-vault rates, relevant only to the singleton gate, which sees one call per vault *creation*).

**Limits, checked 11 Dec 2026** (official docs; URLs in §12):

| Limit (source) | Value | Delu Sync need | Fit |
|---|---|---|---|
| Worker request body (Free/Pro zone) | 100 MB | ≤2 MiB data, ≤16 MiB manifest envelopes | 6–50× headroom |
| Worker memory per isolate | 128 MB | Stream bodies; largest staging is one padded envelope (16 MiB max) | Fits with streaming; buffering whole manifests would still fit, large-file buffering must not happen (chunks are 1 MiB) |
| CPU per invocation, Free / Paid | 10 ms / 30 s default, configurable to 5 min | Sig-verify + hash + route ≈ 2–5 ms expected (measure, slice 0) | Free is *possible* but tight — see §4; Paid removes the question |
| Worker requests, Free | 100,000/day | 8,500/vault/month ≈ 283/day | ~350 vaults before the free ceiling |
| DO storage per object (SQLite) | 10 GB (Paid) | Change log ~1.4 MB steady; device/nonce rows negligible | 1,000× headroom |
| DO key+value / row size (SQLite) | 8 MB | Rows are ids+counters (~120 B); blobs never enter the object | Fits |
| DO CPU per request | 30 s default (Paid, configurable to 5 min) | Append + authorise: microseconds-to-ms of SQL | Fits |
| DO WebSocket message size | 32 MiB (raised from 1 MiB Oct 2025) | Nudge messages are `{"changed":<seq>}` — tens of bytes | Fits |
| DO WebSocket hibernation | Hibernation API: sockets stay connected while the object sleeps; no duration charge while hibernated; auto ping/pong does not wake it | Nudge sockets idle for hours; wake per PUT batch | The designed-for case. *Risk:* hibernation support in `workers-rs` (vs TypeScript) is slice 0's first question; fallback is no socket on the hosted path (poll on foreground) — the protocol already treats the nudge as optional |
| R2 object / upload (single-part) | 5 TiB object; 5 GiB single-part upload | ≤16 MiB envelopes | Fits trivially |
| R2 egress | Free, all storage classes | Sync is download-heavy on the peer device | The structural advantage over per-GB egress pricing elsewhere |
| R2 concurrent writes per key | 1/s per key | Keys are unique random ids; one write ever per key | Fits by construction |
| D1 (considered, §5) | 10 GB/DB (Paid), 2 MB max row, 500 MB/DB on Free | Change rows would fit; blobs must not (2 MB row cap < 16 MiB manifests, and anyway wrong tool) | Rejected on roles, not size |

**Durable Objects vs D1, decided: DO SQLite per vault** (full comparison §5). The per-vault object is the natural serialiser for the sequence log (single-threaded, gap-free order with no distributed-lock code), the natural home for device records, nonces, quota counters and nudge sockets, and its delete-the-object lifecycle *is* vault deletion. D1 would shard by vault-hash across 10 GB databases, force a separate sequencing scheme, add a second store to back up, and still leave WebSocket hibernation needing an object. D1's one advantage — cross-vault SQL queries — is precisely what this protocol forbids itself: the server must never need to ask questions across vaults.

---

## 4. Costs: Cloudflare Paid, with the free tier's real ceiling

Line items (Paid plan, checked 11 Dec 2026): Workers **$5/month minimum**, includes 10M requests + $0.30 per extra million, 30M CPU-ms + $0.02 per extra million CPU-ms, no egress charge. Durable Objects: 1M requests included + $0.15/M, 400k GB-s duration included + $12.50/M GB-s (billed in 128 MB units, rounded up), SQLite rows read 25B/write 50M included then $0.001/M reads and $1/M writes, SQL storage 5 GB-month included + $0.20/GB-month. R2 Standard: storage $0.015/GB-month today, **$0.0185 from 1 Jan 2027** (existing subscriptions 15 Mar 2027 — priced at $0.0185 below), Class A (PUT) $4.50/M after 1M free, Class B (GET) $0.36/M after 10M free, egress free. Billable units round up to the next million (R2/DO docs). The $5 subscription also includes the DO/KV usage below; storage fees stack on top.

| Scale | Workers req + CPU | DO req + duration + storage | R2 storage | R2 Class A (PUTs) | R2 Class B (GETs) | **Total / month** | Per vault |
|---|---|---|---|---|---|---|---|
| **1,000 vaults** | $5.00 (8.5M req and 26M CPU-ms both inside included) | $0.60 (3.5M over → 4M × $0.15) + $0 + $0 | $0.56 (30 GB over free × $0.0185) | $13.50 (2.9M over → 3M × $4.50) | $0 (3.9M ≤ 10M free) | **≈ $20** | **2.0 ¢** |
| **10,000 vaults** | $5 + $22.50 (75M over) + $4.50 (225M CPU-ms over) | $6.60 (44M over) + $0 + $7.40 (37 GB over × $0.20) | $7.21 (390 GB over) | $171.00 (38M over) | $10.44 (29M over) | **≈ $235** | **2.3 ¢** |
| **100,000 vaults** | $5 + $252.00 (840M over) + $50.40 (2,520M over) | $67.35 (449M over) + $12.50 (duration rounds to 1M GB-s) + $83.00 (415 GB over) | $73.81 (3,990 GB over) | $1,750.50 (389M over) | $136.80 (380M over) | **≈ $2,431** | **2.4 ¢** |

Marginal cost per added vault at scale, for the open-question arithmetic: requests 0.26 ¢ + CPU 0.05 ¢ + DO requests 0.07 ¢ + R2 storage 0.07 ¢ + **R2 Class A 1.76 ¢** + R2 Class B 0.14 ¢ ≈ **2.4 ¢/vault/month** (range §2: ~2–4 ¢ depending on edit collapse and measured CPU). Egress is $0 at every scale — on a server that charges per-GB egress, the same traffic (peer downloads ≈ PUT volume) would add a second dominant line; this is the single strongest hosting argument for Cloudflare here.

**The lever, named honestly:** 73% of the marginal cost is R2 Class A — one paid operation per blob PUT. Packing many small note envelopes into one PUT (an outer envelope whose plaintext is a bundle of inner envelopes) would cut PUT count several-fold. It complicates the protocol (partial failure, per-blob addressing inside bundles, GC granularity) and is therefore a stated later revision (sync-protocol §7.8), triggered when hosted volume makes the saving worth the complexity — at 100k vaults the saving is ~$1,700/month, at 1k it is ~$10. Build the simple thing first; measure.

**Free tier fit.** The free allowances are *account-wide*, not per vault: R2 Class A 1M/month binds first at **~250 vaults** (3,900 PUTs each), then R2 storage 10 GB-month at ~250 vaults (40 MB each), then Workers Free 100k requests/day at ~350 vaults, with DO free limits (100k requests/day, 13,000 GB-s/day, 5 GB total SQLite storage, SQLite-backed objects only) comfortably above those. Two qualitative risks ride along: the 10 ms Free CPU cap (unmeasured for Ed25519-verify-plus-hash until slice 0) and 500 MB D1-style ceilings if anyone later shards wrongly. Verdict: **the free tier can host a real beta of ~200 vaults, and that is its job** — but the Paid plan's $5 flat base removes the CPU question and every ceiling above at any plausible beta size, which is why the recommendation is Paid from the first hosted vault. Nobody should design *to* the free tier and then migrate under pressure.

**Spending guardrail:** Workers and Durable Objects both support account spending limits that reject new invocations past a threshold. The hosted deployment sets one (owner-chosen; the deploy doc's numbers suggest a limit that pages the owner long before it blocks users) so an abuse loop — someone minting vaults against the creation throttle's gaps — becomes an alert, not a bill.

---

## 5. D1 considered and rejected (the comparison behind §3's choice)

D1 is Cloudflare's serverless SQL database: rows read/written priced identically to DO SQLite ($0.001/M reads, $1/M writes beyond included 25B/50M), storage $0.75/GB-month beyond 5 GB included (DO SQL: $0.20/GB-month — D1 storage is 3.75× dearer past the free allowance), max database 10 GB paid / 500 MB free, max row/string/BLOB 2 MB, single-threaded per database. Against this protocol's needs: (1) sequencing wants a total order *per vault* — in D1 that means a global sequence table (cross-vault contention, a hot row for every PUT on Earth) or per-vault databases hashed across shards (10 GB caps force shard-count decisions at ~500k vaults, and one vault's log can never move shards); a Durable Object *is* the per-vault sequence, correctly ordered by construction. (2) Blobs cannot live in D1 rows (2 MB cap vs 16 MiB manifests) — so D1 would be a second store next to R2 anyway, holding only ids and counters, at higher storage prices than the object that also holds the nudge sockets. (3) Vault deletion in D1 is row surgery across shards; in DO it is `deleteAll()` plus object teardown. (4) Cross-vault SQL — D1's genuine strength — is a capability this protocol deliberately refuses itself (sync-protocol §7.1). D1 remains the right tool the day an operator wants JSONL analytics over their own metadata; it is the wrong tool for the ordering path. Nothing in the client changes either way: `Store` (§8) is the seam.

## 6. Self-hosting: one binary, SQLite, filesystem

The reference server is MIT, one Rust binary (`axum` over the shared core, §8), no account system, no telemetry, no phone-home. Layout:

```text
delu-sync-server/
  config.toml            listen addr, data dir, TLS-or-proxy note, CORS origins,
                         default quota (2 GiB/vault), signup open|closed|token
  data/
    meta.db              SQLite: vaults, devices, changes (seq), nonces, pairings, quotas
    blobs/<vault_id>/<blob_id>.blob      envelopes, as uploaded
    backups/             operator's own (rsync the data dir; see §9)
```

- **Run it:** `cargo run -p delu-sync-server` for development; a Docker image (multi-arch, non-root, data dir as the one volume) for everyone else; systemd unit in the repo for the bare-metal path. TLS terminates at the operator's reverse proxy (the repo ships a Caddyfile example — automatic certificates, five lines) and the binary binds loopback or a unix socket by default; it can also serve TLS directly if built with the `tls` feature (rustls), for operators who prefer one process.
- **Same knobs as hosted, sane defaults:** quota default 2 GiB/vault (the hosted 256 MiB is a *hosting* policy, not a protocol limit), rate limits as sync-protocol §7.5, signup closed-or-token by default on a fresh install (an open signup on a public IP is an abuse invitation; the first vault creation with the CLI-provided token is the bootstrap).
- **Same tests:** the conformance suite (§8) runs against this binary over HTTP on loopback through `tower::ServiceExt::oneshot` in CI (no sockets, no network), and a manual smoke script pushes a real two-device round trip.
- **Cost to the user:** whatever their existing always-on box or cheapest VPS costs; marginal cost of Delu Sync itself rounds to zero (the binary idles at 0, no polling, bounded by the same quotas). A 20 MB vault is 40 MB on disk with history headroom.

## 7. Other hosting worth naming (briefly)

| Option | Shape | Verdict |
|---|---|---|
| **Hetzner-class VPS + the axum binary** | $4–6/month small VPS (operator's market price, not a quote), Caddy for TLS | The self-host path with training wheels; also a legitimate *hosted* fallback if Cloudflare terms ever move. Egress on such plans is typically bundled generously but is the operator's problem to watch |
| **Fly.io / container platforms** | Container + volume for blobs and SQLite | Works — containers are the universal solvent — but pays container/volume prices to re-learn what Durable Objects give natively (per-vault ordering, hibernating sockets, no machine to patch). Only relevant if the owner already runs things there |
| **Cloudflare Containers** (Worker-adjacent) | The axum binary in a CF Container | The escape hatch if `workers-rs` hibernation or DO ergonomics disappoints: same binary, CF edge in front. Costs container duration; not the first choice |
| **S3-compatible object storage + any tiny API host** | Blobs on S3/R2-compatible storage, sequencing in SQLite/Postgres | Portable and fine; strictly more moving parts than DO+R2 for the hosted case, and S3-class egress pricing reintroduces the §4 line Cloudflare deletes |

None of these changes the client or the protocol. That is the point of §8.

## 8. One codebase, two deployments (the decision)

**Pick: shared Rust core, two thin adapters.** Concretely:

```text
crates/delu-crypt/          envelopes, slot, pairing wraps, signature canon. (wasm-clean core)
crates/delu-sync/           (existing) merge rules + manifest fold/plan (pure)
crates/delu-sync-server/    handler core: pure request→response over a Store trait
                            (vaults, devices, seq log, nonces, quotas, blob bytes)
  src/store.rs              trait + in-memory impl (CI's fake; no sockets anywhere)
  src/http_axum.rs          adapter: rusqlite Store + filesystem BlobStore (self-host)
  src/http_worker.rs        adapter: DO-SQLite Store + R2 BlobStore (hosted), feature-gated
apps/delu-pad/.../delu_cloud/  client engine over delu-ports (Vault/HttpClient/SecretStore)
```

- The handler core knows nothing about sockets, SQL dialects or Cloudflare APIs: it takes a parsed request (method, path, headers, body bytes) and a `Store`, and returns a response. Both adapters are translation. Sequencing, authorisation, quotas, pairing state machines and error codes exist **once**, so hosted and self-hosted cannot drift into two protocols wearing one name.
- **Conformance suite** (the contract's teeth): a test crate of black-box protocol scenarios — create vault, pair device (incl. wrong-code and expiry paths), PUT/GET round-trip, idempotent re-PUT, `409` on id reuse, changes cursor paging, concurrent manifests → fork merge, revoke-then-write, quota and rate-limit codes, oversize rejection, vault delete grace — run three ways: in-memory store (every CI push, no network), `axum` via oneshot (every CI push), Worker under Miniflare/workerd (manual + pre-deploy; Miniflare is a faithful local runtime, not a network). The client engine is tested against the in-memory store behind a fake `HttpClient` (`RecordingHttp`/`ReplayHttp` already exist in `delu-ports`), so a full two-device sync runs in CI with zero sockets.
- **Why not TypeScript Worker + Rust server sharing tests:** the conformance suite would pass while the implementations silently diverge in the gaps the suite doesn't cover (nonce-window edges, quota counting, error-code spelling) — and the divergence surface is exactly the security-relevant surface. The crypto (envelopes, signing) would exist twice too, while the client already forces it to exist in Rust/wasm. `workers-rs` is mature enough for this shape (Durable Objects with SQLite storage are a documented, exampled API — `#[durable_object]` + `SqlStorage`; the crate is at 0.9.x, mid-2026. The two genuine unknowns — WebSocket hibernation ergonomics and Ed25519-verify CPU in wasm — are slice 0's acceptance questions with named fallbacks, §10.)
- **Toolchain honesty:** the Worker deploys with Wrangler from its crate directory (`wrangler.jsonc` beside the `workers-rs` crate) — the established path for that toolchain; resource provisioning (R2 bucket, DO migrations) is scripted and idempotent, run by the owner. This project otherwise follows the repo's CLI preference (Cloudflare `cf` CLI where it covers the operation); the Worker deploy itself is a `workers-rs` artifact and Wrangler is the tool that ships it. No credentials, tokens or account ids ever enter the repo.

## 9. Operations (hosted)

- **Logging:** Worker logs carry method, path *shape* (vault/blob ids redacted to a short hash), status and latency. No bodies, no signatures, no IPs beyond the hashed daily abuse bucket (sync-protocol §7.1). Self-hosted binary defaults match.
- **Backups:** R2 is the data; DO SQLite holds ordering and device records. A nightly export (R2 bucket copy + per-vault DO storage dump via the object's own export path / `wrangler` tooling) to owner-chosen storage, 30-day retention. **Deleted vaults leave backups within one cycle** — that is the honest form of sync-protocol §7.5's purge promise, and the copy never promises more.
- **Restore drill:** quarterly, restore one vault into a scratch deployment and complete a sync round against it. An untested backup is a rumour.
- **Garbage collection:** superseded blobs (unreferenced by any manifest in the last 100-manifest window) become delete candidates. A client-driven GC (an admin device periodically sends an authenticated delete list; the vault object acknowledges and R2 deletes land after a 7-day delay alarm, cancellable by any newer manifest referencing them — ids are random, so a delayed delete of a just-referenced blob is the only race, and the delay plus reference re-check closes it) keeps steady-state storage at the §2 ×2 assumption. Until GC ships, the 256 MiB quota is the bound and history growth (~0.5 MB/day worst case per vault) is the owner's dashboard number to watch.
- **Abuse response:** close signups (gate object flag), lower per-IP creation limits, spending-limit alert. There is no user to ban — vaults are pseudonymous — so the levers are creation friction and quotas, both already in the protocol.
- **Upgrades:** Worker versions deploy atomically with rollback (Workers versions); DO migrations are additive-only (new tables/columns), matching the data-epoch discipline of VERSIONING.md — a migration that breaks an older client is a minor bump and a two-release rollout, never a flag day. The self-hosted binary upgrades by replacing the image; `meta.db` migrations run on boot and refuse newer-than-known schemas with a plain sentence.

## 10. Phased plan (slices, each independently shippable, tests before merge)

No real network in any test. "Mock server in CI" means the in-memory store + fake `HttpClient` (§8); loopback `oneshot` only where an HTTP stack itself is under test.

| Slice | Work | Acceptance (all must pass) |
|---|---|---|
| **0. Spike** (throwaway, local Miniflare only — no deploy) | `workers-rs` hello-Worker + one SQLite DO + R2 put/get + hibernating echo socket; measure Ed25519 sign/verify and SHA-256(1 MiB) CPU in wasm | Answers recorded in the slice commit: hibernation works from Rust (or fallback chosen); verify+hash < 10 ms (Free viable) or ≥ (Paid assumed); numbers replace §2's guesses |
| **1. `delu-crypt`** | Envelope, slot, EVK proof, pairing wraps, request-signing canon; `RandomSource` port + adapters; test vectors | Vectors pass on native + wasm32; `cargo xtask core-wasm build` clean; `cargo deny check` clean; wasm size delta recorded against the Article 1 guardrail; wrong-key/tamper/transplant vectors all fail closed |
| **2. Server core + conformance** | `delu-sync-server` handler core + in-memory store; the §8 scenario suite | Every scenario green against the in-memory store in CI; error codes/cursor semantics exactly as sync-protocol §7.5 (suite is generated from the spec's tables, reviewed as such) |
| **3. Self-host binary** | `axum` adapter (rusqlite + filesystem), config, Docker image, Caddy example, signup token bootstrap | Conformance green via oneshot; manual two-device smoke over loopback TLS; fresh-install signup closed by default proven by test |
| **4. Client engine** | Manifest fold/plan in `delu-sync`; sync rounds (pull/merge/push), journal, debounce triggers, state store; Settings block + status/banner reuse; pairing flow UI with compare-code | Two simulated devices (in-memory vaults + fake server) converge through: offline edits, concurrent edits (callout + copy), edit-vs-delete, JSONL union with a newer-version unknown event preserved byte-for-byte, epoch max; kill-and-resume mid-first-sync loses nothing; zero idle wake-ups proven by the debounce unit tests |
| **5. Worker adapter** | DO-SQLite + R2 adapters behind the same core; gate object; spending limit; conformance under Miniflare; cost measurement at reference load | Conformance green under Miniflare; measured CPU/req replaces §2 (if >10 ms, hosted=Paid is confirmed in writing); a 1,000-vault reference-load replay lands within 2× of §4's $20 |
| **6. Web client hardening** | OPFS state store, session unlock flow, foreground/nudge triggers, eviction re-download | Web build completes the slice-4 scenario set in the Orca browser (manual, recorded); empty-OPFS start re-downloads without touching local files |
| **7. Rotation, recovery, GC** | Key rotation + device removal flows; passphrase-recovery enrolment; delayed-delete GC | Removed device's next write is `403 revoked`, its reads die ≤60 s, post-rotation blobs unreadable to it, pre-rotation copied blob honestly documented as readable; recovery with wrong passphrase fails closed and rate-limits; GC never deletes a referenced blob (property test over random manifest graphs) |
| **8. Hosted beta** *(owner's OK required; nothing before)* | Provision account resources, add network.md/allowlist rows, deploy, create-gate closed-then-open | Owner sign-off recorded; spending limit set; backup + one restore drill done; §7.7 copy ships verbatim in substance; signup friction proven under a synthetic abuse run |

Deliberately later, each with its own spec revision: blob packing (§4 lever), resumable chunk uploads, manifest sharding, CRDT/live collaboration.

## 11. Open questions for the owner (recommendations are the spec's current position)

**Q1. Hosted pricing: free within quota, or paid from the start?**
*Recommendation: free within the 256 MiB quota, abuse-gated signups; revisit when volume makes §4's table someone else's problem.* Reasoning: marginal cost is ~2.4 ¢/vault/month — at 1,000 vaults the whole service is ~$20/month, less than one coffee subscription, and free-with-quota is the only model consistent with "no Delu account" (payment *is* an account). The risk is not the per-vault cost but the abuse tail (vault-creation spam), which the gate object + quotas + spending limit exist to bound. If the owner prefers, a future paid tier ("more space, same protocol") bolts on without protocol change; charging before there are users to charge would tax the beta that proves the thing.

**Q2. Quotas: is 256 MiB hosted / 2 GiB self-hosted / 1 GiB max file the right shape?**
*Recommendation: yes as proposed.* Derivation, with product choices and platform limits kept apart:

- *Evidence — real library sizes.* The shipped demo library (`platforms/web/delu-demo`, checked 11 Dec 2026) is 156 files / 624 KB on disk; its essays run 2.7–5.5 KB. The perf harness's 2,000- and 15,000-note scratch libraries are 12-byte stubs (`tools/perf/idle_probe.py`) — they measure indexing, not bytes, and are not evidence for storage sizing. The task's reference model (2,000 notes, 20 MB) therefore already assumes ~10 KB/note — long-essay average, generous for text. Sidecars (`.delu/annotations/`, graph log) add an estimated 10–20% on top of note text for an annotated library; they are inside the 20 MB model, not additional to it.
- *Evidence — attachments dominate when present.* Text is KB-scale; attachments are MB-scale (the perf probe's sample photo is a 28 KB JPEG; phone photos are routinely 2–4 MB — stated as a typical-device assumption, not measured here). A vault with 100 phone photos carries ~200–400 MB of attachments against ~20 MB of text: any quota sized for text alone (say 50 MB) breaks exactly the users with photos, while a photo vault's *operations* cost is unchanged (one chunked PUT per MB either way).
- *The arithmetic.* Quota = (reference text library 20 MB + attachments allowance ~100 MB) × 2 for retained superseded versions between GC runs ≈ 240 MB → rounded to the binary 256 MiB. Equivalently: ~128 MiB of current library. The ×2 history factor is the §2 steady-state assumption (40 MB stored for a 20 MB library) applied to the whole.
- *Platform limits — none binds.* DO SQLite allows 10 GB per object; R2 objects cap at 5 TiB; the 100 MB request-body ceiling is per-request, not per-vault; Workers Paid has no storage ceiling relevant here. Nothing Cloudflare-side forces 256 MiB, 128 MiB or 1 GiB. (Free-tier account ceilings — R2 10 GB-month storage, 1M Class A/month — bind at ~250 vaults regardless of per-vault quota, §4.)
- *Cost — storage is not the constraint.* At $0.0185/GB-month, a vault filled to a 256 MiB quota costs $0.0046/month in storage; 100 MiB would cost $0.0018 and 1 GiB $0.0185. The dominant hosted cost is PUT operations (1.76 ¢/vault/month marginal, §4), which the quota does not bound directly — the PUT rate limit does. So the quota's real function is abuse containment (a filled vault is bounded damage; an unfilled one is bounded by rate limits), and shrinking it saves fractions of a cent while risking "quota exceeded" for photo-bearing libraries. 256 MiB is the point where the reference library has 12× headroom on text and a typical photo set fits under the history factor.

Self-hosted default 2 GiB/vault: same derivation, operator's-disk edition — the operator bears storage cost directly, 2 GiB covers text + attachments + history for libraries well past reference size, and the knob is one config line. The 1 GiB max-file cap exists because chunked resume is a later slice (sync-protocol §7.4); a user with a 2 GiB video collection is the documented audience for git/folder sync meanwhile. If the owner wants a different hosted number, the trade to weigh is support moments vs abuse surface, not platform limits or storage dollars — both are rounding errors at any quota in the 100 MiB–1 GiB band.

**Q3. Passphrase: prompted-optional at creation (current spec), required, or device-keys-only?**
*Recommendation: prompted-optional, with a nudge and plain consequences stated at the prompt.* Reasoning: device-keys-only is the simplest story and the most forgiving day-to-day, but one lost-and-reset phone later the cloud copy is permanently dark — for a backup-shaped feature that is the worst failure mode there is. Required-passphrase maximises recoverability and maximises support tickets ("it won't accept my vault") plus the web session-unlock friction (sync-protocol §7.6). The slot costs one Argon2id (~100 ms class) at unlock/rotation moments only. If the owner picks device-only, slices 2/7 simplify (no slot, no EVK, no recovery endpoint) and §7.7's copy gets one sentence shorter and one outcome harsher.

**Q4. Hosted hostname and operator — placeholder until decided.**
*Recommendation: none needed for slices 0–7 (everything runs locally/in-memory). Before slice 8, the owner picks the hostname (e.g. `sync.delu.pad`), owns the Cloudflare account, and signs the network.md/allowlist rows.* Reasoning: the hostname leaks into shipped code, consent copy and the allowlist in one motion; it should be chosen once, deliberately, by the person who will get paged. The spec keeps `{host}` symbolic everywhere else so this decision blocks nothing.

Assumptions taken (change them here and the affected sections move): two devices per vault in the cost model; 90-day change-log retention; GC as slice 7 (storage grows unbounded-but-quota'd until then); hosted on Cloudflare Paid ($5 base) from the first public vault rather than optimising for the free tier; QR *scanning* after manual code entry.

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
