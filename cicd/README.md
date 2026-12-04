# cicd: local CI and release with Dagu

Four [Dagu](https://dagu.sh) DAGs run on this machine: `ci.yaml` runs the checks of `.github/workflows/ci.yml`, `release-web.yaml` builds the release web app, `release-native.yaml` builds the Android release APK and the macOS app and checks their sizes, and `perf.yaml` measures idle CPU, memory and frame times. The budgets they enforce are in `budgets.json` (see CONSTITUTION.md). Dagu is one binary. It runs each step as a local shell command, keeps its state in files, and needs no server or account. These DAGs were written and run with Dagu 2.28.1 (`dagu version`).

## Files

| Path | What it is |
| --- | --- |
| `cicd/ci.yaml` | Local mirror of `.github/workflows/ci.yml`: gates first (fmt, clippy), then root tests, the wasm32 build, and the app's native build, tests and FAST web build. |
| `cicd/release-web.yaml` | Release web build through `scripts/web-build.sh` into `dist/delu-web`, then a size report (raw and gzip -9 bytes per file). |
| `cicd/release-prepare.yaml` | Version, every gate, budgets, notes draft and the release commit. Publishes nothing. |
| `cicd/release-publish.yaml` | Checks the release commit, tags `vX.Y.Z`, pushes the tag; owner only. GitHub Actions (`release.yml`) does the rest. |
| `cicd/nightly.yaml` | Gates, then the web build and macOS bundle with the nightly version. Publishes nothing. |
| `cicd/release-native.yaml` | Android release APK (`VARIANT=release scripts/android-build.sh`) and macOS .app and .dmg (`app/scripts/release.sh`, ad-hoc signed, never launched), each checked by `scripts/size-gate.py`. On demand. |
| `cicd/perf.yaml` | Not in the default CI. Release and devtools builds, then `app/tools/perf/perf_run.py`: idle CPU and footprint on scratch libraries of 2,000 and 15,000 notes, typing, scroll, open-a-note and search frames, delu-graph benches when the crate exists, the token report, and web typing recorded as manual. Writes `perf-results/<run>/report.json` and `diff.txt` and fails when a budget is over. On demand, and nightly at 03:00 when `dagu scheduler` runs. |
| `cicd/budgets.json` | The numbers the gates read, each with its status (stated, measured, proposed). |
| `scripts/size-gate.py`, `scripts/token-report.py` | The size gate (web, apk, macos) and the token report (cache hit rate, tokens and cost per run, median and p95, regression check). |
| `scripts/ci-local.sh` | Runs `ci.yaml` with `DAGU_HOME` set to `cicd/.dagu` and exits non-zero when a step fails. |
| `cicd/.dagu/` | Dagu's home for these DAGs: run history, logs, base config. Created on the first run, gitignored. |

## Run

From the repository root:

```sh
scripts/ci-local.sh                 # the CI DAG; exit status 0 only if every step passed
```

or by hand:

```sh
export DAGU_HOME="$PWD/cicd/.dagu"  # keeps Dagu's data and logs in cicd/.dagu, not in your global Dagu home
dagu start cicd/ci.yaml             # runs to completion, prints the step tree, exits 1 on failure
dagu status ci                      # latest ci run: each step's state and log path
dagu start cicd/release-web.yaml    # release web build, then the size report
dagu status release-web
```

The DAG name is the file name (`ci`, `release-web`). `dagu start` runs in the foreground and leaves nothing running afterwards.

A DAG file cannot set `DAGU_HOME`, because Dagu reads it from its own environment. Without it, Dagu uses your global folders (`~/Library/Application Support/dagu` and `~/.config/dagu/base.yaml`), so set it in the shell as above or use the wrapper.

Optional web UI, on a free port of your choice:

```sh
DAGU_HOME="$PWD/cicd/.dagu" dagu server --host 127.0.0.1 --port 8099 --dags cicd
```

Open http://127.0.0.1:8099. Dagu warns that no `auth.mode` is set and falls back to its built-in auth, which may ask for a local admin account on the first visit; any account is stored in `cicd/.dagu/`. The server listens on 127.0.0.1 only. Stop it with Ctrl-C.

## What ci.yaml runs

`depends` sets the order. Steps with no dependency between them run in parallel.

| Step | Runs | Mirrors (ci.yml job) |
| --- | --- | --- |
| `fmt` | `cargo fmt --all -- --check` | fmt |
| `clippy` (after fmt) | `cargo clippy --workspace --all-targets -- -D warnings -W clippy::pedantic` | clippy (native) |
| `test` (after clippy) | `cargo test --workspace` | test (macOS only here) |
| `wasm32` (after clippy) | `cargo build --workspace --target wasm32-unknown-unknown` | wasm32 build |
| `wasm32-clippy` (after clippy) | `cargo clippy --workspace --target wasm32-unknown-unknown -- -D warnings` | wasm32 job (clippy step) |
| `evals` (after clippy) | `cargo run -p delu-evals -- --out evals-report.json --compare evals/results/baseline-mock.json --tolerance 0.02` | evals job |
| `check-network` | `scripts/check-network.sh` | network job: no host outside `cicd/network-allowlist.txt` in shipped sources |
| `no-dev-keys` (after clippy) | `scripts/check-no-dev-keys.sh` | no-dev-keys job |
| `no-dev-proxy-web` (after app-web, in the root) | `scripts/check-no-dev-keys.sh --web` | no-dev-proxy-web job (and the app (web) job's grep) |
| `app-build` (after clippy, in `app/`) | `cargo build --locked`: compiles the app, never launches it | app (macOS) |
| `app-clippy` (after app-build, in `app/`) | `cargo clippy --locked --workspace --all-targets -- -D warnings` | app (Linux) job, clippy step |
| `app-clippy-wasm` (after clippy, in `app/`) | `cargo clippy --locked --target wasm32-unknown-unknown --bin quiet_md -- -D warnings` | app-clippy-wasm job |
| `app-test-fdl` (after app-build, in `app/`) | `cargo test -p fdl_core --locked` | app (Linux) fdl_core tests |
| `app-test` (after app-build, in `app/`) | `cargo test -p quiet_md --locked`: the whole suite | app (Linux) job, Test quiet_md step |
| `token-report` (after evals) | `delu-evals --usage-out`, then `scripts/token-report.py` against `evals/results/token-baseline.json`: fails when tokens or cost per run (median or p95) rise by more than 5 % or the cache hit rate falls | the evals job in ci.yml (an added step) |
| `web-release` and `size-gate-web` (after clippy) | The release web build into `app/target/web-size`, then `scripts/size-gate.py web`: fails over the web download budgets. Slow (a profile-changing build is about 4.5 minutes of compile and more cold) | none: the GitHub web job builds FAST |
| `app-web` (after clippy, in `app/`) | `FAST=1 zsh web/build.sh target/web-ci`, which writes `app/target/web-ci` | app (web) |

Every step runs under `bash -eo pipefail` (GitHub's default for `run:`), with `PATH=$HOME/.cargo/bin:$PATH` in front of its command. `CARGO_TERM_COLOR=never` keeps the logs free of colour codes; CI sets `always`.

**Fail fast.** fmt and clippy run first, so the slow app builds never start after a fmt or clippy failure. Once a step fails, Dagu starts no new step, marks the steps that depend on it `aborted`, and runs the failure handler, which prints where to look. Steps that are already running are not killed, so a run ends when they finish.

Not mirrored: the Linux and Windows jobs and the macOS and Windows test matrix (this is one Mac), CI's caches and its artifact upload.

## What release-web.yaml runs

1. `wasm-opt-check` fails unless `wasm-opt` (binaryen) is on PATH. The release build runs `wasm-opt -Oz`, and `app/web/build.sh` skips that step silently when the tool is missing, so the check fails here instead. app/DELU.md describes the tools.
2. `build` runs `scripts/web-build.sh "$PWD/dist/delu-web"` (the web profile, not FAST).
3. `size-report` prints the raw and `gzip -9` size of every file in `dist/delu-web`, with totals. `dist/` is gitignored.
4. `size-gate` runs `scripts/size-gate.py web dist/delu-web` and fails the run when the folder or the first load is over 35 MB, the wasm is over 30 MB (guardrails, about 15 % over the measured size), or the compressed folder is over 16 MB.

## What perf.yaml runs

Run it on an idle M-series Mac, on demand with `DAGU_HOME="$PWD/cicd/.dagu" dagu start cicd/perf.yaml`; the nightly run needs `dagu scheduler` (or `dagu start-all`) running with the same `DAGU_HOME`. Steps run one after another so no probe measures another's CPU.

1. `build-release` and `build-devtools`: the app release binary, and the same with `--features devtools` (the harness script driver). Both are copied to `app/target/perf/`.
2. `idle`: `perf_run.py idle` runs `idle_probe.py` on the `large` (2,000 notes) and `stress` (15,000 notes) scenes: 30 s warm-up, then 60 s of visible CPU and footprint, then hidden. The native app is launched only here and in `bench`, against a synthetic library in a temporary folder used as `QUIET_MD_HOME`, and each probe stops only the pid it started.
3. `bench`: `perf_run.py bench` generates a 1,000,000-character document and a 5,000-note vault with a 10,000-word note, then runs the harness scripts `readme-performance.txt` (typing, backspace, scroll), `perf-open.txt` and `perf-search.txt`. Open and search are the step plus the first frame, not the end of background work.
4. `graph`: `cargo bench -p delu-graph` when `crates/delu-graph` exists; otherwise recorded as skipped.
5. `tokens`: the token report over a mock eval run.
6. `web-typing`: recorded as manual; the Orca browser gives no frame times without `orca eval`.
7. `report`: judges every metric against `budgets.json`, writes `report.json` and `diff.txt` (against `perf-results/latest.json`, the previous run) and exits 1 when a budget is over or a metric is missing. `perf-results/` is gitignored.

## API keys for development

CI needs no key: the evals step runs the mock, and `--client live` runs are replayed from committed cassettes (`--replay`). Keys are for a developer's machine only and live in the macOS Keychain (service `delu-pad-dev`):

```sh
scripts/keys.sh set anthropic    # once per key; list and rm also exist
scripts/test-dev-keys.sh         # checks the setup with a throwaway service and the fake server
scripts/check-no-dev-keys.sh     # proves a release build carries no dev-key reader
```

Live tests (`cargo test -p delu-llm --features live`) and live evals (`--client live --max-usd 0.50`) stay out of the DAG. See the README section "API keys for development".

## Logs and history

- `dagu status <dag>` prints each step with its state and log path. The web UI shows the same runs.
- Step output: `cicd/.dagu/logs/<dag>/dag-run_<...>/run_<...>/<step>.<time>.out` (stdout) and `<step>.<time>.err` (stderr).
- DAG-run log: `cicd/.dagu/logs/<dag>/dag-run_<...>/dag-run_<...>.log`.
- Run history: `cicd/.dagu/data/`. Delete `cicd/.dagu/` to clear everything Dagu has recorded.
