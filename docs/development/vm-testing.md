# Headless VM testing with Tart

Native-screen checks without ever launching the app on this Mac's desktop:
Tart runs macOS and Linux (arm64) guests headless (`tart run --no-graphics`),
the host builds the binaries through the [build queue](build-queue.md), and
the guests run them against a temporary `DELU_HOME` seeded with the demo
library. One golden image per OS is kept; every run clones it fresh and
deletes the clone. OrbStack and the Docker context are not touched.

```sh
just vm-test provision linux     # one-time: pull + provision the Fedora golden
just vm-test provision macos     # one-time: pull + provision the Tahoe golden
just vm-test linux --session hyprland --shots
just vm-test linux --session sway --shots
just vm-test linux --session x11 --shots
just vm-test macos --shots
just vm-test linux --session sway --live   # live OpenCode Go via the host dev proxy (below)
just vm-test macos --live --shots
just vm-test prune               # prune Tart caches, report disk
```

`--build` forces a host rebuild (default: reuse the newest artefact).
`scripts/vm-test.sh --help` prints the same summary. Outputs land in
`target/vm-test/<run>/` (`out/` holds self-test reports, logs and PNGs;
screenshots are colour-count checked and near-blank ones fail the run).

## What a run does

1. Clone the golden (`delu-linux-base` / `delu-mac-base`) to a
   `delu-*-run-<timestamp>` work VM.
2. Boot it headless with read-only `dist`/`demo` virtiofs shares and a
   writable `out` share.
3. In the guest: copy the demo library to a fresh `DELU_HOME`, run the
   release binary's `--self-test`, then (with `--shots`) launch on the demo
   library and capture the main screens.
4. Stop the VM and delete the clone (also on interrupt, via trap).

Provisioning is scripted and re-runnable (`provision` refreshes an existing
golden in place): `scripts/vm/linux-guest.sh` and
`scripts/vm/macos-guest.sh` run inside the guest and are baked into the
golden under `/usr/local/lib/delu-vm/`.

## Linux: Wayland first

Guest distro: **Fedora** (`ghcr.io/cirruslabs/fedora:latest`), because Fedora
ships current Hyprland in its official repositories (`dnf install hyprland`)
along with sway, grim, fcitx5 and Mesa — Ubuntu and Debian-stable do not
package Hyprland, so both would need a third-party COPR/PPA.

Tart's Linux graphics device is virtio-gpu scanout only (no host 3D), so
wgpu renders on Mesa's software Vulkan (lavapipe); the guest driver pins
`VK_ICD_FILENAMES` to the lavapipe ICD. Sessions, in order:

| `--session` | What runs |
|---|---|
| `hyprland` | Hyprland in the autologin tty1 logind seat (provisioned in the golden; the effective session is recorded in `out/session.txt`), then direct DRM/headless, seatd, nested under headless sway, else sway |
| `sway` | `sway --headless` (wlroots headless backend) |
| `x11` | Xvfb (last-resort fallback; no fractional scaling) |

Screenshots are `grim`'s on Wayland and ImageMagick `import` on X11. The
in-app devtools `shot` capture is macOS-only in-tree (it bails on Linux), so
Linux shots also exercise the real decorations, scaling and tiling the
compositor shows. Keyboard probes go in as real compositor keys (`wtype`):
Settings (Ctrl+,), Graph (Ctrl+Shift+G), a clipboard round-trip read back
with `wl-paste`, an fcitx5 IME probe, a compositor resize, fractional scales
1.25/1.5, and idle CPU from `/proc`. Probe failures are logged in `out/`
they do not fail the run; a failed self-test or a blank home shot does.

## macOS

Guest: Tahoe base (`ghcr.io/cirruslabs/macos-tahoe-base:latest`, 4 CPU /
8 GB / 1440x900). Provisioning applies the Tart headless keychain workaround
(empty-password login keychain in the throwaway guest) and bakes the guest
driver. Runs use the host-built release `.app` for `--self-test` and a
host-built `devtools` binary (no `dev-keys`, no `perf-hud`) with
`FDL_SCRIPT` (`scripts/vm/macos-steps.txt`: home, graph, settings, search)
for in-app screenshots at the default size.

## Keychain prompts

The recipe for counting macOS keychain prompts across an update is in [QA recipe: keychain prompts](qa-keychain-prompts.md).

## Disk

Tart data lives in the main checkout: `TART_HOME` defaults to
`<main>/target/vm/.tart`, resolved with `git rev-parse --git-common-dir`
(the `scripts/cargo-cache.sh` idiom), so the goldens survive worktree
removal. Outside a git tree it falls back to this checkout's
`target/vm/.tart`; set `TART_HOME` to override either way. Budget at
2026-12-10 host state (~114 GB free):

| Item | Size |
|---|---|
| macOS Tahoe base pull | ~25 GB download; clone grows sparsely |
| Fedora golden (30 GB disk) | 20 GB minimum image, sparse |
| Work clone | deleted after every run |

Rules: at most one golden per OS, one ephemeral clone at a time, no
`--suspend`. `just vm-test prune` runs `tart prune --space-budget 2`
(OCI/IPSW caches only, goldens kept; after the first pulls the cache holds
a second copy of each golden disk) and reports usage; `rm -rf target/vm`
reclaims everything (the next `provision` re-pulls). The script refuses to
start a provision without 45 GB (macOS) / 18 GB (Linux) free.

## Live AI runs (`--live`)

With `--live` the guest app talks to OpenCode Go through the host dev proxy;
the key never enters the guest, an image, a log or a screenshot:

- The host script starts `delu-dev-proxy --host <nat-ip>` for the run only
  and kills its own pid after. `--host` (crates/delu-dev-proxy) accepts one
  RFC 1918 local address, only peers from its /24, and no `Origin` header;
  loopback stays the default. The NAT address is found on whichever bridge
  holds 192.168.64.1 (it is not always bridge100).
- Inside the guest, `proxy-forward.py` (baked into the goldens) listens on
  guest 127.0.0.1:8830, the app's hardcoded proxy origin, and pipes to the
  host NAT address. It holds no key and logs no payloads.
- Guest binaries are built with the `dev-proxy` feature (macOS: host cargo;
  Linux: `DELU_APP_FEATURES=dev-proxy` through `scripts/linux-build.sh`,
  test tarball kept separate in `target/vm-test/dist-linux-live/`). No
  `dev-keys`/`personal` feature is ever enabled. The guest's seeded
  preferences select "OpenCode Go via dev proxy" with consent confirmed.
  The seed also turns the dev options on (`reader.dev`): that is what lists
  the proxy provider on a native guest, and a build without the `dev-proxy`
  feature still runs a saved proxy choice as the mock (X05-03).
  The proxy choice also counts as a built-in-key run (the proxy adds the keychain key), so its
  Heavy and Light tiers run `muse-ember-1.1-free` at `high`; the spend guard below still applies.
- Spend guard: the guest polls the app's `delu-usage` stderr lines and stops
  the app at 40 calls or ~$0.50 estimated; the host audits
  `out/usage-totals.txt` afterwards (a few in-flight calls may overshoot).
  The app's own daily cap stays on. Per-call model, tokens and latency land
  in `out/usage.jsonl`; the proxy log adds method/path/status only.
  A `model=mock` row never counts as a call: the poll excludes mock rows,
  `extract` writes `mock_calls=`, and both the guest guard and the host
  audit fail on it, so a silent fallback to the mock cannot pass (P3).

Mocked AI remains the default for every run without `--live`.

## Network and secrets

Guest network is used only while provisioning (ghcr.io pulls, `dnf`).
Runs use the mocked AI by default: no keys, no `dev-keys`/`personal`
features, and `DELU_HOME` always points at a fresh in-guest copy of the
demo library — the guest never sees host notes.

## Troubleshooting

- `tart exec` never answers: the golden lost its guest agent (vanilla
  images lack one; the `*-base`/Fedora images ship it). Re-provision.
- Hyprland exits with "no allocator available": no DRM device was granted
  (seat). The driver retries via seatd and nested-under-sway, then records
  the sway fallback in `out/session.txt` and the attempt logs in `out/`.
- macOS guest fails to boot headless (`SecKeyCreateRandomKey_ios failed`):
  re-run `provision macos` (keychain workaround).
- Leftover work VMs after SIGKILL: `tart list`, then
  `tart delete delu-*-run-*` (goldens are `delu-*-base`, keep those).
- Golden files vanish between boots (driver present right after provision,
  gone at the next boot): `tart stop` can cut power before dirty pages
  land (`dnf` fsyncs, `install` does not). Both guest provisioners `sync`
  before returning; keep it that way.
- Hyprland will not start from a `tart exec` session (no logind seat: aquamarine's DRM backend
  never activates, seatd included). The golden provisions a getty autologin on tty1 whose
  login profiles run Hyprland in that seat session; `run-all` attempt 0 adopts it (sockets under
  `/run/user/<uid>`) and records `hyprland (autologin-seat)` in `out/session.txt`. On failure
  `out/hyprland-autologin-diag.txt` has the sessions, unit, Hyprland log and crash reports.
  The autologin loop is `$LIB/hypr-autologin.sh`, hooked from `.profile`/`.zprofile`/
  `.bash_profile` (a `.profile`-only hook never ran: the autologin shell does not source it).
- Clipboard/IME probes focus the editor by opening the note from the palette (Ctrl+K):
  Escape from Graph does not reliably refocus it, and ydotool clicks do not work in the image
  (no uinput permission; `out/ydotool-diag.txt`). Under Hyprland the clipboard write works
  (`wl-paste` types + readback in `out/`); under sway the same key sequence still loses keys
  after palette close. IME: fcitx5 pinyin preedit reaches the editor as marked text; in this
  headless harness Space commits the latin preedit (no candidate window) — candidate
  selection needs an interactive session to judge.
- macOS guest "Loading the library" page stuck (cold-load stall): not the listing (app log:
  listed in ~1.5 s; Spotlight indexing is already disabled in the golden). The loading fade
  is frame-driven (starts on the 2nd frame drawn after the listing lands) and the parked
  headless window gets no display-link frames during the scripted wait, so the cover never
  faded until an event forced frames. Fixed app-side: `loading::Phase` drops the cover by
  the clock (`FRAMELESS_GONE`, 5 s) when no frame arrives instead of holding it forever.
  Evidence harvest per run: `out/diag-*.txt` (mdutil status) and `out/app-log-*.log`.
