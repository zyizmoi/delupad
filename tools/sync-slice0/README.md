# Delu Sync slice-0 spike (throwaway)

Throwaway measurement Worker for the slice-0 question in
[delu-sync-deploy.md §10](../../docs/spec/specs/delu-sync-deploy.md): does the
Ed25519-verify-plus-hash path fit the Workers Free 10 ms CPU cap, does R2's
own checksum check remove that cost, what CPU limit does a Free Durable
Object get, and does R2's conditional put refuse an existing key?
Results: [delu-sync-slice0-results.md](../../docs/plans/delu-sync-slice0-results.md).

This code is **not shipped and not a server**: one pinned device key, blob
PUT/GET/DELETE only, plus CPU-burn probes. It was deployed to the owner's
Cloudflare account, measured, and deleted (see the results doc). Rebuilding
and redeploying recreates exactly two resources, both named
`delu-sync-slice0-*`; delete them again when done.

## Layout

| Path | What |
|---|---|
| `worker/` | Standalone (non-workspace) workers-rs crate. Pure signing helpers in `auth` (native tests in `tests/auth.rs`); Worker + Durable Object code is `cfg(wasm32)`-only. |
| `worker.config.json` | Build Output worker settings template. `__DEVICE_ED_PUB_HEX__` is substituted at build time. Invocation logs are off (`observability.logs.invocationLogs: false`). |
| `build-output.sh` | Runs `worker-build --release`, assembles `.cloudflare/output/v1` under `cf-out/` (gitignored; holds the public key). |
| `harness/harness.py` | Stdlib-only Python client: pure-Python Ed25519 signing (RFC 8032 self-test), random/synthetic test data, the check + matrix + burn-ladder run. |

## Build and deploy (owner's account, `cf` CLI only)

```sh
# once: cargo install worker-build --version 0.9.0 --locked
python3 harness/harness.py keygen --dir target/delu-sync-slice0   # seed stays in target/, 0600
DEVICE_ED_PUB_HEX=$(cat target/delu-sync-slice0/pub.hex) ./build-output.sh
cf r2 buckets create --name delu-sync-slice0-blobs   # once
cd cf-out && cf deploy --prebuilt --message "slice0 spike"
```

Run the measurements (URL from the deploy output; do not commit it):

```sh
python3 harness/harness.py run --base-url https://<worker>.workers.dev \
  --dir target/delu-sync-slice0 --out results.json --rounds 15 --idle-sec 45 --burn-ladder
```

## Teardown

```sh
cf workers delete delu-sync-slice0-worker --force
cf r2 buckets jobs create delu-sync-slice0-blobs --job-type prefixDelete --prefix "" --force
cf r2 buckets delete delu-sync-slice0-blobs --force
cf workers list   # and: cf r2 buckets list — confirm no delu-sync-slice0-* remains
```

Never reuse the generated seed/pubkey files outside `target/`; the seed is a
credential for the spike Worker only and is worthless after teardown.
