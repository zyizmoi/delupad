# Delupad dev commands: 'just' or 'just --list' shows them all.
# Each recipe runs one script in scripts/ (or the one command it needs). NAME=VALUE arguments after
# the recipe become environment variables for that script: 'just web PORT=8840', 'just dev LIB=target/dev-library'.

set positional-arguments

# Every recipe runs niced and with the shared compile cache (scripts/just-shell.sh sources scripts/cargo-cache.sh).
set shell := ["scripts/just-shell.sh", "-cu"]

# Shared compile cache for every recipe (scripts/cargo-cache.sh): sccache when installed, plain cargo otherwise.
export RUSTC_WRAPPER := env("RUSTC_WRAPPER", `command -v sccache || true`)
export SCCACHE_CACHE_SIZE := env("SCCACHE_CACHE_SIZE", "30G")

# List the recipes.
default:
    @just --list

# One-time setup: enables the repo's git hooks (the pre-commit cargo fmt check, scripts/install-hooks.sh).
setup:
    scripts/install-hooks.sh

# Warm a new worktree's target/ from main-ci's dev build output (docs/development/worktree-warming.md).
warm-worktree *args:
    scripts/warm-worktree.sh "$@"

# Run a command through the pueue build queue (scripts/queue.sh, docs/development/build-queue.md). Heavy
# cargo in this checkout is queued automatically; this is for anything else.
queue *args:
    scripts/queue.sh "$@"

# Dev run of the mac app, rebuilt and relaunched on change (scripts/mac-dev.sh). It opens the show-off demo library by default; LIB=target/dev-library opens the old scratch library.
dev *args:
    scripts/install-hooks.sh
    env WATCH=1 "$@" scripts/mac-dev.sh

# Dev run of the mac app, once (scripts/mac-dev.sh). Same demo library by default; LIB=target/dev-library opens the old scratch library.
mac *args:
    env "$@" scripts/mac-dev.sh

# The mac app on the demo library from a release build, once (RELEASE=1 scripts/mac-dev.sh): true release smoothness. 'just dev-release WATCH=1' rebuilds on change.
dev-release *args:
    env RELEASE=1 "$@" scripts/mac-dev.sh

# Alias for the default of scripts/mac-dev.sh: the show-off library in target/demo-home (RESET=1 copies it again, WATCH=1 rebuilds on change).
dev-demo *args:
    env "$@" scripts/mac-demo.sh

# Release build bundled as target/delu-mac/Delupad.app, then opened (scripts/mac-app.sh; OPEN=0 to skip). Opening needs DELU_HOME on a scratch library, or DELU_OWNER_REAL_LIBRARY=1 for the owner's real one.
app *args:
    env OPEN=1 "$@" scripts/mac-app.sh

# Web dev build on 127.0.0.1:8791, rebuilt on change, with the open page reloading (scripts/web-dev.sh).
web *args:
    env WATCH=1 "$@" scripts/web-dev.sh

# The show-off library as the default library of the quick web build, on 127.0.0.1:8792 (scripts/web-demo.sh; PORT, SKIP_BUILD=1 only serves, /reset starts it again).
web-demo *args:
    env "$@" scripts/web-demo.sh

# Release web build into target/web-release (scripts/web-build.sh).
web-release:
    scripts/web-build.sh

# Debug APK installed on the emulator, launched, and its logcat followed (scripts/android-dev.sh).
android *args:
    env "$@" scripts/android-dev.sh

# Debug APK only (with the Perf HUD), into target/android (scripts/android-build.sh).
apk *args:
    env "$@" scripts/android-build.sh

# Personal arm64 APK: Perf HUD and the baked opencode-go key, debug-signed, into target/android (scripts/android-build.sh --personal).
apk-personal *args:
    scripts/android-build.sh --personal "$@"

# Pixel energy per power rail (slice 1a, docs/development/profiling.md): 'just pixel-energy typing'
# with idle | typing | scrolling | checkme. Holds the Pixel lease with a heartbeat, builds the
# personal APK (SKIP_BUILD=1 reuses it), captures phone-trace.cfg with the ODPM rails, and prints
# mJ/mW per rail for the scenario window. checkme needs DELU_PROBE_CHECKME_X/Y.
pixel-energy scenario *args:
    scripts/pixel-energy.sh "$@"

# Cold/warm startup timing of the release build (slice 1c, macOS): hyperfine around
# tools/perf/startup_probe.py, which launches the app on a temporary DELU_HOME and times the
# first window. Installs hyperfine repo-local under target/tools on first use. RUNS=15 tunes counts.
perf-startup:
    scripts/perf-startup.sh

# Linux release build (tarball + AppImage) in a container (scripts/linux-build.sh): x86_64 by default,
# 'just linux --arch aarch64' for arm64, '--profile test' for the fast no-LTO build (-test names),
# '--distro-matrix' for the pinned cross-distro smoke matrix.
linux *args:
    scripts/linux-build.sh "$@"

# Flatpak bundle (scripts/linux-flatpak.sh: the release bundle, no key, by default; --personal for the owner's x86_64 bundle with the key, --test-arm64 for the VM test bundle).
linux-flatpak *args:
    scripts/linux-flatpak.sh "$@"

# Personal Linux x86_64 build (tarball + AppImage) in a linux/amd64 container (scripts/linux-personal.sh; --preflight for the dry run).
linux-personal *args:
    scripts/linux-personal.sh "$@"

# Closed-beta desktop packages (one build each, one queued heavy task labelled beta-mac/beta-linux
# <version>): Mac ad-hoc signed unsigned .dmg (scripts/beta-mac.sh) and Linux AppImage
# (scripts/beta-linux.sh), both with the beta feature (sync greyed out, "Coming soon").
beta-mac:
    scripts/beta-mac.sh

beta-linux *args:
    scripts/beta-linux.sh "$@"

# Headless VM smoke/screenshots with Tart (scripts/vm-test.sh; docs/development/vm-testing.md):
# 'just vm-test provision linux', 'just vm-test linux --session hyprland --shots', 'just vm-test macos --shots'.
vm-test *args:
    scripts/vm-test.sh "$@"

# Android compile check, no APK: the APK's target and profile (scripts/android-check.sh; PERF_HUD=1 adds the debug APK's Perf HUD).
android-check *args:
    env "$@" scripts/android-check.sh

# Dev proxy for live AI in the web build, on 127.0.0.1:8830 (scripts/dev-proxy; reads the delu-pad-dev keychain key). Serves only the app's endpoints, and only the page on the web dev port (8791 unless PAGE_PORT is set). Flags pass through: 'just proxy --allow-port 8840'.
proxy *args:
    scripts/dev-proxy "$@"

# Dev proxy plus the quick web build together, page URL printed with ?debug&ai=proxy (scripts/web-ai.sh; PORT, PROXY_PORT). Stops the proxy on exit.
web-ai *args:
    env "$@" scripts/web-ai.sh

# Dev API keys in the Keychain: forwards its arguments to scripts/keys.sh (e.g. just keys set anthropic).
keys *args:
    scripts/keys.sh "$@"

# Show the version, or 'just version set 0.1.1' / 'just version check' (scripts/version.sh; the root Cargo.toml is the source).
version *args:
    scripts/version.sh "$@"

# Cut the next numbered owner release on a channel: alpha by default (the owner's own devices,
# embedded key, local only; 0.2.0-alpha.1, .2, ...) or --beta (closed-beta testers, no key):
# changelog section, version bump, release commit and annotated local tag. Refuses a non-main
# or dirty checkout; never pushes or publishes. '--dry-run' only prints the plan
# (scripts/release-internal.sh; docs/development/versioning.md).
owner-release *args:
    scripts/release-internal.sh "$@"

# The CI: cicd/ci.yaml on Dagu (scripts/ci-local.sh).
ci:
    scripts/ci-local.sh

# Main CI after the pre-merge gate: the same DAG, skipping the steps the gate already ran (scripts/ci-local.sh --post-gate).
ci-post-gate:
    scripts/ci-local.sh --post-gate

# Dagu's web UI for the cicd DAGs on http://127.0.0.1:8099 (cicd/README.md).
ci-ui:
    scripts/dagu.sh server --host 127.0.0.1 --port "$(scripts/port-check.sh 8099 dagu)" --dags cicd

# Only the tests a change can affect, from the diff against main (docs/development/testing.md); 'just test-affected --dry-run' says what it would run and why.
test-affected *args:
    cargo xtask test-affected "$@"

# Tests of the default members: the libraries, the CLI and xtask, no GPUI. The app: 'just test -p delu-pad'.
test *args:
    cargo test "$@"

# The build queue's regression check: nested calls stay direct, a full group serialises, a missing group gets its lane's slots, and --print-group picks gate, heavy or light from the checkout path and the command (scripts/test-queue.sh).
test-queue:
    scripts/test-queue.sh

# The shared sccache server's TMPDIR rule: every start uses a stable dir outside every worktree, builds keep theirs (scripts/test-sccache-tmpdir.sh).
test-sccache-tmpdir:
    scripts/test-sccache-tmpdir.sh

# The app tests behind non-default features: the perf-hud and devtools render tests and the dev-keys settings tests (the inert flag: a dev-keys build lists no built-in provider). Owner-run: CI may not name the Perf HUD feature (scripts/test-dev-features.sh).
test-dev-features:
    scripts/test-dev-features.sh

# The script self-tests: the Python unit tests in scripts/tests and tools/perf, the Pixel lock and clean-agents (CI's script-tests step). The keychain ones (test-dev-keys.sh, test-personal-keys.sh) stay by hand.
test-scripts:
    python3 -m unittest discover -s scripts/tests -p '*_test.py'
    python3 -m unittest discover -s tools/perf -p 'test_*.py'
    zsh scripts/test-pixel-lock.sh
    scripts/test-clean-agents.sh
    scripts/test-clean-agents-auto.sh
    scripts/test-beta-host.sh
    scripts/test-sccache-tmpdir.sh
    scripts/test-packaging.sh

# The Android IME edit helpers' unit tests on the host, plain rustc, no NDK or device (CI's android-ime-host step).
test-android-ime:
    scripts/test-android-ime.sh

# The Android SAF picker initial-URI helpers' unit tests on the host, plain rustc, no NDK or device (CI's android-picker-host step).
test-android-picker:
    scripts/test-android-picker.sh

# The build stamp's rules: untracked files are clean, tracked changes are -dirty, the versionCode only grows (scripts/test-version.sh).
test-version:
    scripts/test-version.sh

# Clippy as CI runs it: every crate but the app, all targets, warnings are errors. The app: 'just clippy-app'.
clippy:
    cargo clippy --workspace --exclude delu-pad --all-targets -- -D warnings

# The app's clippy as CI runs it (compiles GPUI).
clippy-app:
    cargo clippy -p delu-pad --all-targets -- -D warnings

# Format the workspace. 'just fmt --check' only reports.
fmt *args:
    cargo xtask fmt "$@"

# A repo guard: brand, network, no-dev-keys [--web], no-hotpatch, no-perf-hud, no-mock, no-voice, patches, secrets, version, size, screenshots, english, no-nucleo ('just guard brand').
guard *args:
    cargo xtask guard "$@"

# Vendored GPUI: 'just vendor check', 'just vendor save <slug>' (vendor/PATCHES.md).
vendor *args:
    cargo xtask vendor "$@"

# The core crates for wasm32 ('just core-wasm build' or 'clippy').
core-wasm *args:
    cargo xtask core-wasm "$@"


# Delu Sync Worker conformance in local workerd (no deploy, no account):
# builds the Worker, serves it locally, runs the HTTP cases.
sync-worker port="8841":
    sh crates/delu-sync-server/scripts/workerd-conformance.sh {{port}}
# Delu evals against the mock baseline, as the CI's evals step runs them (evals/README.md).
evals *args:
    cargo run -p delu-evals -- --client mock --out evals-report.json --compare evals/results/baseline-mock.json --tolerance 0.02 "$@"

# Free disk: finished agent worktrees (`.claude/worktrees` and $HOME/workspaces/delu-pad) and idle build output. Dry run by default; 'just clean-agents --apply --keep id1,id2' acts; 'just clean-agents --auto --apply' is the safe hourly sweep (scripts/clean-agents.sh).
clean-agents *args:
    scripts/clean-agents.sh "$@"

# Dev recipes. Hot-patching is dev only: see docs/research/research-hot-reload.md.
# Every dev recipe carries the Perf HUD (feature perf-hud): ⌘⇧P, or ⌘⌥⇧P where the browser keeps
# it, and the first press also turns developer mode on (docs/development/perf-hud.md).

# Hot-patch the native macOS app on the demo library, the same one `just dev` opens (launches the GUI: owner only).
# LIB=target/dev-library opens the old scratch library, RESET=1 copies the demo again, DRY_RUN=1 prints DELU_HOME only.
# Its first full build is queued; dx serve and its patch rebuilds stay outside the queue.
hot *args:
    env "$@" scripts/mac-hot.sh

# Fail if the hotpatch feature can reach a release or CI build.
check-no-hotpatch:
    cargo xtask guard no-hotpatch

# Fail if the updater feature can reach a shipped (beta, release, web release) build.
# It stays off until Developer ID signing; dev recipes and tests may turn it on.
check-no-updater:
    cargo xtask guard no-updater

# Fail if the Perf HUD feature can reach a release or CI build.
check-no-perf-hud:
    cargo xtask guard no-perf-hud

# Fail if the voice feature can reach any build, shipped or dev (owner, 15 Dec 2026).
# The voice feature stays a by-hand test switch only; no recipe passes it.
check-no-voice:
    cargo xtask guard no-voice
