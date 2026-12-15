#!/bin/zsh
# Cold/warm startup timing of the release build (slice 1c): `just perf-startup`.
#
# hyperfine times tools/perf/startup_probe.py, which launches the release binary against
# a temporary DELU_HOME (never a real library) and stops it at the first window, killing
# only its own pid -- the idle_probe pattern. Cold = a fresh library per launch; warm =
# the same library relaunched after one uncounted first launch. hyperfine's statistics
# over the probe invocations are the numbers to compare run-to-run; the probe's own
# launch_seconds JSON lines are overhead-free and printed alongside.
#
# Wall-clock, so a trend tool, never a gate (REPORT section 5): do not fail CI on these.
# macOS only. Tools install repo-local: hyperfine under target/tools (one-time
# `cargo install --root target/tools hyperfine --locked`, through the build queue).
# Env: RUNS (hyperfine runs per mode, default 10), BIN (release binary path override).
set -u
root=${0:A:h:h}
cd "$root"
runs=${RUNS:-10}
# The release binary is named explicitly here (a speed measurement); startup_probe
# (through tools/app_launch.py) refuses it without this acknowledgement.
export DELU_ALLOW_RELEASE_BINARY=1
bin=${BIN:-$root/target/release/delu-pad}
hf="$root/target/tools/bin/hyperfine"

source "$root/scripts/cargo-cache.sh"  # cargo below goes through the build queue, direct or via just
if [[ ! -x "$hf" ]]; then
  echo "perf-startup: installing hyperfine repo-local under target/tools (one-time)"
  scripts/queue.sh cargo install --root "$root/target/tools" hyperfine --locked
fi
[[ -x "$hf" ]] || { echo "perf-startup: hyperfine not found at $hf" >&2; exit 1; }

if [[ ! -x "$bin" ]]; then
  echo "perf-startup: building the release binary (queued)"
  cargo build --release -p delu-pad --bin delu-pad
fi
[[ -x "$bin" ]] || { echo "perf-startup: release binary not found: $bin" >&2; exit 1; }

mkdir -p "$root/target/perf-results"
for mode in cold warm; do
  echo "perf-startup: $mode start of $bin ($runs runs)"
  # --warmup 1: the first probe invocation pays filesystem-cache costs hyperfine flags
  # as an outlier; the warmup invocation is discarded and is cold/warm in its own right
  # (fresh library, or an uncounted first launch), so the modes stay honest.
  "$hf" --warmup 1 --runs "$runs" --export-json "$root/target/perf-results/startup-$mode.json" \
    "python3 tools/perf/startup_probe.py --binary '$bin' --mode $mode"
done
