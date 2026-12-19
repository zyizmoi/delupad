# cicd: local CI and release with Dagu

Nine [Dagu](https://dagu.sh) DAGs run on this machine: `ci.yaml` is the CI, the checks every change must pass, `release-web.yaml` builds the release web app, `release-native.yaml` builds the Android release APK and the macOS app and checks their sizes, `perf.yaml` measures idle CPU, memory and frame times, and `release-prepare.yaml` with `release-publish.yaml` cut and tag a release while publishing nothing on their own. `nightly.yaml` builds the nightly web and macOS bundles with its budgets. The budgets they enforce are in `budgets.json` (see CONSTITUTION.md). Dagu is one binary. It runs each step as a local shell command, keeps its state in files, and needs no server or account. These DAGs were written and run with Dagu 2.28.1 (`dagu version`).

## Files

| Path | What it is |
| --- | --- |
| `cicd/ci.yaml` | The CI: gates first (fmt, clippy), then root tests, the wasm32 build, the app's native build, tests and FAST web build. `--post-gate` skips the steps the pre-merge gate already ran. The release web build and its size gate are not here. |
| `cicd/release-web.yaml` | Release web build through `scripts/web-build.sh` into `dist/delu-web`, then a size report (raw and gzip -9 bytes per file). |
| `cicd/release-prepare.yaml` | Version, every gate, budgets, notes draft and the release commit. Publishes nothing. |
| `cicd/release-publish.yaml` | Checks the release commit, tags `vX.Y.Z`, pushes the tag; owner only. Nothing else runs on GitHub: a GitHub release, if one is made, is a manual `gh` step (docs/spec/VERSIONING.md, section 9.2). |
| `cicd/nightly.yaml` | Gates, then the release web build with the nightly version and its download budgets, and the macOS bundle. Publishes nothing. |
| `cicd/release-native.yaml` | Android release APK, unsigned for the size checks (`VARIANT=release ALLOW_UNSIGNED=1 scripts/android-build.sh`; a published build is signed from the keychain: `scripts/android-keystore.sh setup`) and macOS .app and .dmg (`scripts/release.sh`, ad-hoc signed, never launched), each checked by `scripts/size-gate.py`. On demand. |
| `cicd/perf.yaml` | Not in the default CI. Release and devtools builds, then `tools/perf/perf_run.py`: idle CPU and footprint on scratch libraries of 2,000 and 15,000 notes, typing, scroll, open-a-note and search frames, delu-graph benches when the crate exists, the token report, and web typing recorded as manual. Writes `perf-results/<run>/report.json` and `diff.txt` and fails when a budget is over. On demand, and nightly at 03:00 when `dagu scheduler` runs. |
| `cicd/mutants.yaml` | Not in the default CI. Mutation testing with cargo-mutants, local only: `cargo mutants --in-diff` over the lines a branch changed in `delu_settings`, `nav_history`, `transfer`, `delu-doc` and the front-matter editor of `delu-md` (`MODE=diff`, the default), or one family of the app whole on a long timeout (`MODE=family`). Survivors (mutants no test noticed) are listed in the log and in `target/mutants/<name>/mutants.out/missed.txt`; they do not fail the run. The work is in `scripts/mutants.sh`, which also runs by hand. Needs `cargo install cargo-mutants --locked` (into `~/.cargo`). |
| `cicd/mutants-monthly.yaml` | The monthly schedule (the 1st, 04:00, when `scripts/dagu.sh scheduler` runs): `mutants.yaml` with `MODE=family`, one family per month (settings, drag, keys). Takes hours; start it by hand on an idle machine. |
| `cicd/budgets.json` | The numbers the gates read, each with its status (stated, measured, proposed). |
| `scripts/size-gate.py`, `scripts/token-report.py` | The size gate (web, apk, macos) and the token report (cache hit rate, tokens and cost per run, median and p95, regression check). |
| `scripts/pixel-perf.sh`, `scripts/pixel-lock.sh` | The optional Pixel CI step and its lock (see "The Pixel step" below). The lock is an atomic `mkdir` under `$TMPDIR` (no `flock` on stock macOS). |
| `scripts/dagu.sh` | `dagu` with this repository's settings: `DAGU_HOME` is the main checkout's `cicd/.dagu` from any worktree, `DAGU_DAGS_DIR` is this checkout's `cicd/`, the shared compile cache is on. Use it for every DAG: `scripts/dagu.sh start cicd/perf.yaml`. |
| `scripts/ci-local.sh` | Runs `ci.yaml` through `scripts/dagu.sh` and exits non-zero when a step fails. `--post-gate` skips the steps the pre-merge gate already ran on the same tree. |
| `cicd/.dagu/` | Dagu's home for these DAGs: run history, logs, base config. Created on the first run, gitignored. |

## Run

From the repository root:

```sh
scripts/ci-local.sh                 # the full CI DAG; exit status 0 only if every step passed
scripts/ci-local.sh --post-gate     # what main runs after the pre-merge gate: skips the steps it already ran
```

or any DAG, through the wrapper:

```sh
scripts/dagu.sh start cicd/ci.yaml             # runs to completion, prints the step tree, exits 1 on failure
scripts/dagu.sh status ci                      # latest ci run: each step's state and log path
scripts/dagu.sh start cicd/release-web.yaml    # release web build, then the size report
scripts/dagu.sh start cicd/perf.yaml           # perf; also nightly at 03:00 under scripts/dagu.sh scheduler
```

The DAG name is the file name (`ci`, `release-web`). `dagu start` runs in the foreground and leaves nothing running afterwards.

A CLI run is one task in the build queue ([build queue](../docs/development/build-queue.md)):
`scripts/ci-local.sh` and `scripts/dagu.sh start <dag>` queue the whole run, which keeps Dagu's own
`max_active_steps` x `CARGO_BUILD_JOBS` budget inside one queue task; the group's second slot is the most
another Rust build can take beside it (owner decision, 8 Dec 2026). A run started from the web UI below is
not queued.

A DAG file cannot set `DAGU_HOME`, because Dagu reads it from its own environment. Without it, Dagu uses your global folders (`~/Library/Application Support/dagu` and `~/.config/dagu/base.yaml`), so use the wrapper (`scripts/dagu.sh`), which sets it to the main checkout's `cicd/.dagu` also when you run from a git worktree. A bare `dagu start` from a worktree with `DAGU_HOME=$PWD/cicd/.dagu` would write to that worktree's own copy and the dashboard would not show the run.

Optional web UI, on a free port of your choice:

```sh
just ci-ui   # scripts/dagu.sh server --host 127.0.0.1 --port 8099 --dags cicd
```

Open http://127.0.0.1:8099. Dagu warns that no `auth.mode` is set and falls back to its built-in auth, which may ask for a local admin account on the first visit; any account is stored in `cicd/.dagu/`. The server listens on 127.0.0.1 only. Stop it with Ctrl-C.

## What ci.yaml runs, and its two modes

`depends` sets the order. Steps with no dependency between them run in parallel, at most `max_active_steps` (3) at once, each cargo with `CARGO_BUILD_JOBS=3`: see [the build budget](../docs/development/build-budget.md).

The DAG has a `DELU_CI_MODE` parameter, default `full`; `scripts/ci-local.sh --post-gate` passes `post-gate`. **Post-gate** skips the steps the coordinator's pre-merge gate already ran on the same tree: `fmt`, `brand`, `check-screenshots`, `check-links`, `clippy`, `test`, `wasm32-clippy`, `app-clippy`, `app-clippy-wasm`, `app-clippy-wasm-dev` and `app-test`. They are recorded as skipped in the run, and `continue_on: skipped` lets the steps below them run. Main runs the DAG in post-gate mode after a batch of merges; the plain run is everything.

Both modes run:

| Step | Runs |
| --- | --- |
| `xtask-build` | `cargo build -p xtask --locked`: the guard binary the other steps call |
| `version-drift` / `version-stamp` | `cargo xtask guard version`, then `scripts/test-version.sh` |
| `dev-feature-guard` | `cargo xtask guard no-hotpatch` |
| `check-network` | `cargo xtask guard network` |
| `big-files` | `cargo xtask guard size` |
| `secrets` | `cargo xtask guard secrets` |
| `demo-seed` | `python3 platforms/web/demo_bundle.py --verify apps/delu-pad/demo/demo.qmdb` |
| `check-shell` | `scripts/check-shell.sh` |
| `deny` | `cargo deny check bans licenses sources` |
| `app-build` | `cargo build -p delu-pad --locked`: compiles the app, never launches it |
| `app-build-dev-keys` | the same with the inert `--features dev-keys` flag (enables nothing; a dev-keys build lists no built-in provider) |
| `app-check-android` | `zsh scripts/android-check.sh`: the app for `aarch64-linux-android`; prints a notice and passes where the NDK, cargo-ndk or the target is missing |
| `wasm32` | `scripts/xtask.sh core-wasm build`: the core crates for wasm32-unknown-unknown |
| `evals` / `evals-graph` | the `delu-evals` mock and graph runs against the committed baselines |
| `token-report` | `delu-evals --usage-out`, then `scripts/token-report.py` against the committed token baseline |
| `no-dev-keys` | `cargo xtask guard no-dev-keys` |
| `no-perf-hud` | `cargo xtask guard no-perf-hud`: the Perf HUD is in every dev recipe and in no release or CI graph |
| `no-dev-proxy-default` | `cargo metadata --format-version 1 --locked --filter-platform wasm32-unknown-unknown`, then fails if `dev-proxy` is in `delu-pad`'s default feature set: the release web build passes no features (`platforms/web/build.sh` adds them only under `FAST`). About a second, no compile. The built release wasm is scanned in nightly and release-web, on the wasm they already build |
| `app-web` | `FAST=1 zsh platforms/web/build.sh target/web-ci`, then a `cp -c` clone at `target/ci-web/<short sha>/` with `qa-stamp.txt`: the build QA serves ([ports](../docs/development/ports.md), "QA") |
| `perf-build` | the plain release binary for the idle probe, copied to `target/perf/delu-pad-release`; release-profile dependencies come from the shared sccache |
| `perf-sizes` | `scripts/size-gate.py binary target/perf/delu-pad-release` and `wasm target/web-ci/delu_pad_bg.wasm`: the release binary (`macos.binary`) and the FAST wasm `app-web` built (`web.wasm_fast_raw`), each failing the run over its budget |
| `perf-idle` | `tools/perf/perf_run.py idle`: idle CPU, footprint and wake-ups on scratch 2,000- and 15,000-note libraries (temporary `DELU_HOME`, stops only its own pid). Depends on every other compile-heavy step, so it never measures beside cargo from this DAG |
| `perf-report` | `tools/perf/perf_run.py report --required idle.cpu_pct.2k,idle.cpu_pct.15k`: the idle metrics against `cicd/budgets.json`, printed as a table, exit 1 over budget. The Mac frame bench is nightly-only (see "What perf.yaml runs") |
| `pixel-frames` | optional Pixel 7 step (`scripts/pixel-perf.sh`), in parallel (depends only on `xtask-build`): prints `pixel: skipped (<reason>)` and passes when the phone is absent, locked or busy; see "The Pixel step" below |
| `trim` | `scripts/clean-agents.sh --apply --trim-only --trim-ci`: dead rustc objects, last |

Full mode also runs these; post-gate mode records them as skipped:

| Step | Runs |
| --- | --- |
| `fmt` | `scripts/xtask.sh fmt --check` |
| `brand` | `cargo xtask guard brand` |
| `check-screenshots` | `cargo xtask guard screenshots` |
| `check-links` | `cargo xtask links` |
| `clippy` | `cargo clippy --workspace --exclude delu-pad --all-targets --locked -- -D warnings` |
| `test` | `cargo test --workspace --exclude delu-pad --locked` |
| `wasm32-clippy` | `scripts/xtask.sh core-wasm clippy` |
| `app-clippy` | `cargo clippy -p delu-pad --locked --all-targets -- -D warnings` |
| `app-clippy-wasm` | the same for wasm32 with `--bin delu-pad` |
| `app-clippy-wasm-dev` | the same with `--features dev-proxy,dev-seed,debug-api`, the quick web build's features |
| `app-test` | `cargo test -p delu-pad --locked`, the whole suite |

The release web build, its size gate and the built release wasm's dev-proxy scan are not in this DAG; they run on the nightly release web build (`cicd/nightly.yaml`) and in `cicd/release-web.yaml` before a web deploy, on the wasm those builds already make.

Every step runs under `bash -eo pipefail`, with `PATH=$HOME/.cargo/bin:$PATH` in front of its command. `CARGO_TERM_COLOR=never` keeps the logs free of colour codes.

**Fail fast.** In full mode, fmt and clippy run first, so the slow app builds never start after a fmt or clippy failure. Once a step fails, Dagu starts no new step, marks the steps that depend on it `aborted`, and runs the failure handler, which prints where to look. Steps that are already running are not killed, so a run ends when they finish.

## What release-web.yaml runs

1. `wasm-opt-check` fails unless `wasm-opt` (binaryen) is on PATH. The release build runs `wasm-opt -Oz`, and `platforms/web/build.sh` skips that step silently when the tool is missing, so the check fails here instead. docs/architecture/APP.md describes the tools.
2. `build` runs `scripts/web-build.sh "$PWD/dist/delu-web"` (the web profile, not FAST).
3. `dev-keys-scan` runs `cargo xtask guard no-dev-keys --no-build --debug-api` over the packaged wasm and page: no dev-key reader, baked personal key, dev-proxy entry or debug API in what ships. This is the deploy-tree half of the dev-proxy check; the per-merge CI only resolves the default feature set, so no second wasm build is needed here.
4. `size-report` prints the raw and `gzip -9` size of every file in `dist/delu-web`, with totals. `dist/` is gitignored.
5. `size-gate` runs `scripts/size-gate.py web dist/delu-web` and fails the run when the folder or the first load is over 35 MB, the wasm is over 30 MB (guardrails, about 15 % over the measured size), or the compressed folder is over 16 MB.

`cicd/nightly.yaml` runs the same `size-gate-web` (`scripts/size-gate.py web dist/delu-nightly-web`) on its nightly release web build, and `no-dev-proxy-web` scans that build's web-profile wasm with app-web's FAST wasm as the positive control, so both checks still run every night now that the release build is off the per-merge path.

## What perf.yaml runs

Run it on an idle M-series Mac, on demand with `scripts/dagu.sh start cicd/perf.yaml`; the nightly run needs `scripts/dagu.sh scheduler` (or `start-all`) running. Steps run one after another so no probe measures another's CPU.

1. `build-release` and `build-devtools`: the app release binary, and the same with `--features devtools` (the harness script driver). Both are copied to `target/perf/`.
2. `idle`: `perf_run.py idle` runs `idle_probe.py` on the `large` (2,000 notes) and `stress` (15,000 notes) scenes: before each window the probe waits for quiescence (CPU under 0.5% for 5 consecutive 1 s samples, at least the 30 s warm-up on the visible window, capped at 180 s; the wait is the `idle.settle_seconds.2k`/`.15k` metric), then 60 s of visible CPU and footprint, then hidden. The native app is launched only here and in `bench`, against a synthetic library in a temporary folder used as `DELU_HOME`, and each probe stops only the pid it started.
3. `bench`: `perf_run.py bench` generates a 1,000,000-character document and a 5,000-note vault with a 10,000-word note, then runs the harness scripts `readme-performance.txt` (typing, backspace, scroll), `perf-open.txt` and `perf-search.txt`. Open and search are the step plus the first frame, not the end of background work.
4. `graph`: `cargo bench -p delu-graph` when `crates/delu-graph` exists; otherwise recorded as skipped.
5. `tokens`: the token report over a mock eval run.
6. `web-typing`: recorded as manual; the Orca browser gives no frame times without `orca eval`.
7. `report`: judges every metric against `budgets.json`, writes `report.json` and `diff.txt` (against `perf-results/latest.json`, the previous run) and exits 1 when a budget is over or a metric is missing. `perf-results/` is gitignored.

Main CI (`cicd/ci.yaml`, both modes since 10 Dec 2026) runs the idle probe and the size gates every run, serialized after all other cargo steps so nothing measures beside a build from this DAG: `perf-build` (the plain release binary, release-profile dependencies from the shared sccache), `perf-sizes`, `perf-idle` (the full 2k/15k scenes, about 4 minutes of sampling) and `perf-report` (idle metrics only, `--required`). The Mac frame/latency bench (`perf_run.py bench`: typing, scroll, open, search, graph canvas, shell) is **nightly-only in this DAG**: its p95s are wall-clock and inflated 2–3× beside sibling builds on this shared Mac — measured 10 Dec 2026, typing p95 5.42 ms standalone vs 15.8 ms in a post-gate run beside other agents' builds (budget 8 ms), with every frame metric inflated together while the rusage-based idle numbers stayed put. An every-run frame gate here would be flaky-red for other agents' load, so the bench runs in `perf.yaml` on an idle Mac (which also keeps the `shell` scene, whose `clickrow Areas` step no longer matches the sidebar, and the shell hover/idle-draws budgets). Release-profile cargo time measured 10 Dec 2026: plain release build 4m38s sccache-warm; the devtools variant this DAG no longer builds added 2m18s, and the bench subset measured 2m16s standalone.

## The Pixel step (optional), and the Android probe by hand

`pixel-frames` in `cicd/ci.yaml` runs in parallel with the Mac work (it depends only on `xtask-build`) and only when the shared Pixel 7 (serial `YOUR_PIXEL_SERIAL`) is attached as a device, unlocked, and free. Availability is checked read-only (`adb devices`, then `dumpsys window`/`dumpsys power` after the one allowed `KEYCODE_WAKEUP`); a locked phone is never unlocked. One holder at a time, via the lock in `scripts/pixel-lock.sh` (an atomic `mkdir` under `$TMPDIR` — stock macOS has no `flock` — with a pid file and a stale lock stolen after its pid dies and the lock ages past `DELU_PIXEL_LOCK_STALE_S`, default 300 s). If any check fails the step prints `pixel: skipped (<reason>)` and passes.

When it runs, `scripts/pixel-perf.sh` builds the personal APK (`just apk-personal`, so the owner's phone is never downgraded to a keyless build; the APK stays in `target/android/` and is never copied or published), prints its size against the proposed 60 MB `android.apk` budget as a **warning only** (the personal debug APK is over it; the blocking gate is the release APK in `cicd/release-native.yaml`), runs `tools/perf/android_frames_probe.py` (cold/warm drawer open and note switch, judged against `android.navigation_*` in `budgets.json`), then a 30 s idle sample with the demo library (`android.idle_cpu_pct`, `android.idle_ctxt_switches_per_s`). The app is force-stopped at the end and the lock released. Over-budget numbers fail the step; a skip never does. Phone rules: `install -r` only, no uninstall/`-d`/`pm clear`, no settings changed outside Delupad (no rotation, no screen timeout), demo library only.

Blink draw is a hard gate: the probe's 10 ms idle-blink target fails the step (`pixel blink: FAIL …`). It was warning-only while the caret blink re-rendered the Workspace root every 500 ms (measured 16–21 ms on 10 Dec 2026; pre-fix steady blink was 27.6 ms, `docs/plans/android-frames-rootcause.md`). The partial-redraw fix (`docs/plans/caret-blink-cost.md`, vendor patch 0145) repaints only the caret overlay per blink: worst blink draw measured 5.0–5.9 ms over three runs after, against 17.5–19.7 ms before. Navigation frames (33.3 ms) and the idle budgets above stay hard gates.

QA rounds: take the lock before touching the phone, so a CI run and a hand session never collide:

```sh
source scripts/pixel-lock.sh
pixel_lock_acquire || { echo "pixel: skipped (lock held)"; exit 0; }
trap pixel_lock_release EXIT
scripts/pixel-lock.sh try    # exit 0 only when the lock is free (for a check without taking it)
```

By hand, the whole CI step is:

```sh
zsh scripts/pixel-perf.sh    # availability checks, just apk-personal, frames probe, idle check
```

or just the frames probe (installs `-r` itself unless `--skip-install`):

```sh
python3 tools/perf/android_frames_probe.py \
    --apk target/android/delu-pad-personal-latest.apk \
    --case all --runs 3 --out target/pixel-probe/manual
```

`--case` is `cold`, `warm`, `switch` or `all` (default `all`); traces land in `--out` and are not committed. Budgets: worst navigation frame 33.3 ms (`android.navigation_frame_ms`), no idle blink draw over 10 ms after a switch. Coordinates are the Pixel 7's and overridable via `DELU_PROBE_*_X/Y` environment variables (see the probe's docstring).

## API keys for development

CI needs no key: the evals step runs the mock, and `--client live` runs are replayed from committed cassettes (`--replay`). Keys are for a developer's machine only and live in the macOS Keychain (service `delu-pad-dev`):

```sh
scripts/keys.sh set anthropic    # once per key; list and rm also exist
scripts/test-dev-keys.sh         # checks the setup with a throwaway service and the fake server
cargo xtask guard no-dev-keys     # proves a release build carries no dev-key reader
```

Live tests (`cargo test -p delu-llm --features live`) and live evals (`--client live --max-usd 0.50`) stay out of the DAG. See the README section "API keys for development".

## Pre-commit hook

`.githooks/pre-commit` runs `rustfmt --check --edition 2024` on the staged `.rs` files (vendored `vendor/` trees and merge commits are skipped) and blocks the commit with the list of unformatted files, because `cargo fmt --check` is the first CI step. `scripts/install-hooks.sh` sets `core.hooksPath` to `.githooks` when it is unset; `just setup`, `just dev`, `scripts/ci-local.sh` and every script that sources `scripts/cargo-cache.sh` call it, and the setting is shared by all worktrees. Fix with `cargo xtask fmt`; `git commit --no-verify` bypasses it.

## Pre-push hook

`.githooks/pre-push` runs the same `rustfmt --check --edition 2024` (with `rustfmt.toml`, as `xtask/src/fmt.rs` does) on the `.rs` files outside `vendor/` that the pushed commits changed, so merge commits, which pre-commit skips, are covered. The range comes from the refs git sends on stdin (a new branch is compared with all remote refs), else `@{u}..HEAD`, else every tracked `.rs` file. On failure it prints the file list and `run scripts/xtask.sh fmt`. `git push --no-verify` bypasses it.

## Logs

Every step's output is viewable live in the dashboard (`just ci-ui`, http://127.0.0.1:8099). Open a run, then a step: the Log pane follows the file as the step writes it (LIVE badge). A direct link to a step's log is `/dags/<dag>?run=<run id>&def=run&step=<step>&dock=log`.

What makes that work, and what to keep when you add a DAG or step:

- **One log per step.** Every DAG sets `log_output: merged`: stdout and stderr go to one file, `<step>.<time>.<run>.log`, interleaved in the order they were written. Cargo writes its progress to stderr, so with the default separate `.out`/`.err` files the stdout tab of a build step was empty. Never redirect a step's output to `/dev/null` or to a file only that step knows; a script that must capture a stream sends it to the log as well (`perf_run.py` streams the probes' stdout and stderr and prints the app's own log tail; `>&2` puts a message in the log without putting it into an `output:` variable).
- **Streams, not bursts.** Dagu flushes a running step's file every 500 ms. Each DAG sets `CARGO_TERM_COLOR=never` and `CARGO_TERM_PROGRESS_WHEN=never` (no colour codes, no carriage-return progress bar), `NO_COLOR=1`, and `PYTHONUNBUFFERED=1` (Python scripts print when they print, not when a 4 KB buffer fills). Cargo and rustc write whole lines, so nothing else needs line buffering. A new tool that buffers when it is not on a terminal needs its own switch in `env:`.
- **Sub-DAGs, not scripts that start Dagu.** A DAG that runs another one uses `call: <name>` (`nightly.yaml` and `release-prepare.yaml` call `ci`, `release-prepare.yaml` calls `release-web`). The callee runs as a child run: its own graph, steps and logs, one click from the calling step ("Open sub-run"). A step that runs `scripts/ci-local.sh` or `dagu start` would hide the whole nested run in one log. A child DAG does not inherit the caller's `env:`, so every DAG carries the block above. The name is found in `DAGU_DAGS_DIR`, which `scripts/dagu.sh` sets to this checkout's `cicd/`, so a worktree calls its own copies.
- **Scripts called by a step** (`web-build.sh`, `android-build.sh`, `release.sh`, `size-gate.py`, `perf_run.py`, the perf probes) print to the step's stdout and stderr, so they are in the step's log. They are not separate DAGs.
- **Worktrees and the one dashboard.** `scripts/dagu.sh` always sets `DAGU_HOME` to the main checkout's `cicd/.dagu`, so a run from `internal-worktrees/*`, a run of `perf.yaml`, `release-*.yaml` or `nightly.yaml`, and a nested run all land in the data and logs the server reads. The server's `--dags cicd` is the main checkout's `cicd/`: a worktree's run of `ci` is listed under `ci`, and its run page opens from the stored run, so it shows the worktree's steps even when the file in main differs. The "Definition" view of a run is the stored copy. A DAG file that is not in the server's `--dags` folder (a scratch DAG outside the repo) has no workflow page, but `/dag-runs/<name>/<run id>` still opens the run with its logs.
- **Retention.** Every DAG sets `hist_retention_days: 14`. Dagu removes a DAG's runs older than that, with their logs, as part of its cleanup. The base config in `cicd/.dagu/base.yaml` (not versioned) says 30 for a DAG that sets nothing. A very chatty step (`cargo deny` wrote 400 KB) is the main source of growth; delete `cicd/.dagu/logs/<dag>` by hand to clear one DAG sooner.

## Where things are

- `scripts/dagu.sh status <dag>` prints each step with its state and log path. The web UI shows the same runs.
- Step output: `cicd/.dagu/logs/<dag>/dag-run_<...>/run_<...>/<step>.<time>.<run>.log` (stdout and stderr together).
- DAG-run log: `cicd/.dagu/logs/<dag>/dag-run_<...>/dag-run_<...>.log`. A child run's logs are in `cicd/.dagu/logs/run_<...>/`.
- Run history: `cicd/.dagu/data/`. Delete `cicd/.dagu/` to clear everything Dagu has recorded.
