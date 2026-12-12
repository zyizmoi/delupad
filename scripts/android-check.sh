#!/bin/zsh
# Compile-check the app for Android, short of building an APK: the CI guard for a target-only cfg
# break the host and wasm builds never see (main once dropped BackStep from nav_history.rs for
# Android alone: the APK build caught it, CI stayed green).
# usage: scripts/android-check.sh
# Same target and profile as the APK build (scripts/android-build.sh's
# `cargo ndk -t arm64-v8a … build --profile android -p delu-pad --lib`, which carries the Perf HUD
# in the debug variant), plus the binary target, with `check` instead of `build`: the same compile
# the APK does, without the link. PERF_HUD=1 adds the feature here, as the debug APK has it; CI
# leaves it off, so CI's graph has no dev-only code.
# Needs cargo-ndk, the Android NDK and the aarch64-linux-android target (rust-toolchain.toml installs
# it). With any of them missing it prints a notice and exits 0, so CI stays usable on a machine that
# has no Android toolchain.
set -eu
here=${0:A:h}; root=${here:h}
# The whole check is one queued task (docs/development/build-queue.md), like the APK build.
if [ -z "${DELU_QUEUED:-}" ] && [ -z "${DELU_NO_QUEUE:-}" ]; then
  exec "$root/scripts/queue.sh" "$here/android-check.sh" "$@"
fi
export PATH="$HOME/.cargo/bin:$PATH"
. "$here/cargo-cache.sh"
cd "$root"

# A missing toolchain is a notice locally, and a failure where the check is required (CI sets
# DELU_ANDROID_CHECK_REQUIRED=1, cicd/ci.yaml): there a skip would leave the gate green having compiled nothing.
notice() {
  if [ "${DELU_ANDROID_CHECK_REQUIRED:-0}" = 1 ]; then
    echo "android-check: $1; the check is required here (DELU_ANDROID_CHECK_REQUIRED=1)" >&2
    exit 1
  fi
  echo "android-check: $1; skipping the Android compile check" >&2
  exit 0
}

# The same NDK lookup as scripts/android-build.sh.
command -v cargo-ndk > /dev/null 2>&1 || notice "cargo-ndk is not installed (scripts/android-build.sh needs it too)"
export ANDROID_HOME=${ANDROID_HOME:-/opt/homebrew/share/android-commandlinetools}
if [ -z "${ANDROID_NDK_HOME:-}" ]; then
  ANDROID_NDK_HOME=$(ls -d "$ANDROID_HOME"/ndk/* 2> /dev/null | sort -V | tail -1 || true)
fi
if [ -z "${ANDROID_NDK_HOME:-}" ] || [ ! -d "$ANDROID_NDK_HOME" ]; then
  notice "no Android NDK found (looked at ANDROID_NDK_HOME and $ANDROID_HOME/ndk)"
fi
export ANDROID_NDK_HOME

# rust-toolchain.toml already asks rustup for the target; this is the machine where it did not.
libdir=$(rustc --print target-libdir --target aarch64-linux-android 2> /dev/null || true)
if [ -z "$libdir" ] || ! ls "$libdir"/libcore-*.rlib > /dev/null 2>&1; then
  notice "the aarch64-linux-android target is not installed (rustup target add aarch64-linux-android)"
fi

features=()
if [ -n "${PERF_HUD:-}" ]; then features=(--features perf-hud,dock-mic); fi
note=
[ ${#features} -eq 0 ] || note=" with the Perf HUD (the debug APK's features)"
echo "android-check: cargo ndk -t arm64-v8a check -p delu-pad --profile android$note (the APK's target)"
cargo ndk -t arm64-v8a check -p delu-pad --profile android --locked ${features[@]+"${features[@]}"}
