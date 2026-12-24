# Delupad dev commands: 'just' or 'just --list' shows them all.
# Each recipe runs one script in scripts/ (or the one command it needs). NAME=VALUE arguments after
# the recipe become environment variables for that script: 'just web PORT=8840', 'just dev LIB=target/dev-library'.

set positional-arguments

# scripts/just-shell.sh is plain `sh`, plus the optional local setup some machines add (scripts/local-env.sh).
set shell := ["scripts/just-shell.sh", "-cu"]

# A maintainer's own recipes, when that file exists (scripts/local-env.sh says where). Absent: nothing changes.
import? '~/.config/delupad/overlay.just'

# List the recipes.
default:
    @just --list

# One-time setup: enables the repo's git hooks (secrets, brand and format checks; scripts/install-hooks.sh).
setup:
    scripts/install-hooks.sh

# Dev run of the mac app, rebuilt and relaunched on change (scripts/mac-dev.sh). It opens the demo library by default; LIB=target/dev-library opens the scratch library.
dev *args:
    env WATCH=1 "$@" scripts/mac-dev.sh

# Dev run of the mac app, once (scripts/mac-dev.sh). Same demo library by default.
mac *args:
    env "$@" scripts/mac-dev.sh

# The mac app on the demo library from a release build, once (RELEASE=1 scripts/mac-dev.sh). 'just dev-release WATCH=1' rebuilds on change.
dev-release *args:
    env RELEASE=1 "$@" scripts/mac-dev.sh

# Release build bundled as target/delu-mac/Delupad.app (scripts/mac-app.sh; OPEN=1 also opens it, which needs DELU_HOME on a scratch library).
app *args:
    env "$@" scripts/mac-app.sh

# Web dev build on 127.0.0.1:8791, rebuilt on change, with the open page reloading (scripts/web-dev.sh).
web *args:
    env WATCH=1 "$@" scripts/web-dev.sh

# The demo library as the default library of the quick web build, on 127.0.0.1:8792 (scripts/web-demo.sh; PORT, SKIP_BUILD=1 only serves, /reset starts it again).
web-demo *args:
    env "$@" scripts/web-demo.sh

# Your own provider keys for live tests, evals and the dev proxy: 'just dev-keys set anthropic', 'list', 'rm <name>' (scripts/dev-keys.sh).
dev-keys *args:
    scripts/dev-keys.sh "$@"

# Release web build into target/web-release (scripts/web-build.sh).
web-release:
    scripts/web-build.sh

# Linux release build (tarball + AppImage) in a container (scripts/linux-build.sh): x86_64 by default, 'just linux --arch aarch64' for arm64.
linux *args:
    scripts/linux-build.sh "$@"

# Debug APK into target/android (scripts/android-build.sh; docs/development/android.md).
apk *args:
    env "$@" scripts/android-build.sh

# Show the version, or 'just version set 0.1.1' / 'just version check' (scripts/version.sh; the root Cargo.toml is the source).
version *args:
    scripts/version.sh "$@"

# Only the tests a change can affect, from the diff against main (docs/development/testing.md); 'just test-affected --dry-run' says what it would run and why.
test-affected *args:
    cargo xtask test-affected "$@"

# Tests of the default members: the libraries, the CLI and xtask, no GPUI. The app: 'just test -p delu-pad'.
test *args:
    cargo test "$@"

# The script self-tests: the Python unit tests in scripts/tests and tools/perf, the installer and packaging checks.
test-scripts:
    python3 -m unittest discover -s scripts/tests -p '*_test.py'
    python3 -m unittest discover -s tools/perf -p 'test_*.py'
    scripts/test-install.sh
    scripts/test-packaging.sh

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

# A repo guard: brand, changes, network, no-keychain-dev, no-hotpatch, no-perf-hud, no-mock, no-test-flush, no-updater, no-voice, no-trial-ledger, patches, secrets, version, size, temp-dirs, test-checks, screenshots, english, no-nucleo ('just guard brand'); 'just guard build-paths <files>' scans finished packages for build-machine paths.
guard *args:
    cargo xtask guard "$@"

# Vendored GPUI: 'just vendor check', 'just vendor save <slug>' (vendor/PATCHES.md).
vendor *args:
    cargo xtask vendor "$@"

# The core crates for wasm32 ('just core-wasm build' or 'clippy').
core-wasm *args:
    cargo xtask core-wasm "$@"

# Hot-patch the native macOS app on the demo library (scripts/mac-hot.sh; launches the GUI, dev only: no release or CI build may carry it).
hot *args:
    env "$@" scripts/mac-hot.sh

# Delu evals against the mock baseline, as CI runs them (evals/README.md).
evals *args:
    cargo run -p delu-evals -- --client mock --out evals-report.json --compare evals/results/baseline-mock.json --tolerance 0.02 "$@"

# Delu Sync Worker conformance in local workerd (no deploy, no account): builds the Worker, serves it locally, runs the HTTP cases.
sync-worker port="8841":
    sh crates/delu-sync-server/scripts/workerd-conformance.sh {{port}}

# The finished Cloudflare sync server and its SHA-256, in crates/delu-sync-server/build (no deploy, no account).
sync-worker-build:
    scripts/sync-worker-build.sh

# Everything .github/workflows/ci.yml checks, in its order (needs cargo-nextest and cargo-deny; left out: the app's tests, 'just test -p delu-pad', and the Windows cross-check, 'cargo xtask windows-clippy', about 3 minutes).
check:
    cargo xtask fmt --check
    for g in brand changes network no-keychain-dev no-hotpatch no-perf-hud no-mock no-test-flush no-updater no-voice no-trial-ledger patches secrets version size temp-dirs test-checks screenshots english no-nucleo; do cargo xtask guard "$g" || exit 1; done
    cargo xtask links
    cargo xtask vendor check
    cargo deny check bans licenses sources
    cargo clippy --workspace --exclude delu-pad --all-targets --locked -- -D warnings
    cargo clippy -p delu-pad --all-targets --locked -- -D warnings
    cargo xtask core-wasm build
    cargo xtask core-wasm clippy
    cargo nextest run --workspace --exclude delu-pad --locked --profile ci
    cargo test --doc --workspace --exclude delu-pad --locked
    cargo test -p delu-sync-server --features axum --locked
