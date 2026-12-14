#!/usr/bin/env bash
# The app's tests that compile only with non-default features, which the default CI test run never builds
# (repo review A16-01): the perf-hud and devtools render tests (render_tests.rs perf_hud, perf_hud_frame,
# region_counts) and the delu_settings tests under the inert dev-keys flag (a dev-keys build
# lists no built-in provider). An owner-run check ('just
# test-dev-features'): CI files may not name the Perf HUD feature (cargo xtask guard no-perf-hud), so this
# is the one place that runs them. Both runs go through the build queue (scripts/cargo-cache.sh).
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
# shellcheck source=cargo-cache.sh
. "$root/scripts/cargo-cache.sh"
echo "test-dev-features: cargo test -p delu-pad --features perf-hud,devtools (render tests)"
cargo test -p delu-pad --locked --features perf-hud,devtools render_tests
echo "test-dev-features: cargo test -p delu-pad --features dev-keys (delu_settings: no built-in provider)"
cargo test -p delu-pad --locked --features dev-keys delu_settings
echo "test-dev-features: ok"
