#!/usr/bin/env bash
# The packaging scripts' rules: what each one builds without being told. Runs the real scripts in a
# throwaway checkout with stand-ins for docker, cargo and the build steps: no build, no container,
# no keychain.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/.." && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/delu-packaging-test.XXXXXX")
trap 'rm -rf "$work"' EXIT
fail() { echo "test-packaging: FAIL: $*" >&2; exit 1; }
pass() { echo "test-packaging: ok: $*"; }
# Nothing a caller exported may change what the scripts decide.
unset DELU_APP_FEATURES DELU_PRERELEASE DELU_STAMP DELU_BUILD_ID DELU_BUILD_NUMBER \
  DELU_PERSONAL DELU_QUEUED DELU_QUEUE_LABEL VARIANT FORMAT ALLOW_UNSIGNED ABI

repo=$work/repo
mkdir -p "$repo/scripts/lib" "$repo/platforms/linux/flatpak" "$work/bin" "$work/home/.cargo/bin"
cp "$root/rust-toolchain.toml" "$repo/"
cp "$root/scripts/version.sh" "$root/scripts/linux-build.sh" "$root/scripts/linux-flatpak.sh" \
  "$root/scripts/beta-linux.sh" "$root/scripts/beta-mac.sh" "$repo/scripts/"
cp "$root/scripts/lib/channel.sh" "$repo/scripts/lib/"
cp "$root/platforms/linux/Dockerfile.release" "$root/platforms/linux/Dockerfile.flatpak" "$repo/platforms/linux/"
cp "$root/platforms/linux/flatpak/app.delu.pad.yml" "$repo/platforms/linux/flatpak/"
: > "$repo/scripts/cargo-cache.sh"
printf '#!/bin/sh\necho personal-build >> "$CALLS"\nexit 1\n' > "$repo/scripts/linux-personal.sh"
printf '#!/bin/sh\necho "label=$DELU_QUEUE_LABEL prerelease=${DELU_PRERELEASE:-none}" >> "$CALLS"\n' > "$repo/scripts/release.sh"
# The scripts run these by path.
chmod +x "$repo"/scripts/*.sh
version() { printf '[workspace.package]\nversion = "%s"\n' "$1" > "$repo/Cargo.toml"; }

# docker: answers the probes of linux-build.sh, records the build's environment and stops there.
cat > "$work/bin/docker" <<'EOF'
#!/bin/sh
case "$*" in
  info | "image inspect "*) exit 0 ;;
  *"uname -m") echo x86_64 ;;
  *"df -Pk /t") printf 'h\nx 1 1 99999999 1 /t\n' ;;
  *linux-release-container.sh*)
    for arg in "$@"; do
      case $arg in DELU_APP_FEATURES=* | DELU_STAMP=*) echo "$arg" >> "$CALLS" ;; esac
    done
    exit 1
    ;;
esac
EOF
chmod +x "$work/bin/docker"
export CALLS=$work/calls

# built NAME [VAR=value…] -- script args…: run a packaging script up to its container build.
built() {
  : > "$CALLS"
  local env=()
  while [ "$1" != -- ]; do env+=("$1"); shift; done
  shift
  (cd "$repo" && env ${env[@]+"${env[@]}"} PATH="$work/bin:$PATH" HOME="$work/home" \
    DELU_NO_QUEUE=1 DELU_BUILD_TIME=20260102T0304Z DELU_BUILD_ID=abc1234 DELU_BUILD_NUMBER=1 \
    bash "$@" >"$work/out.log" 2>&1) || true
}
has() { grep -qx -- "$1" "$CALLS" || fail "$2: no '$1' in: $(tr '\n' ' ' < "$CALLS") / $(tail -3 "$work/out.log")"; }
hasnt() { if grep -q -- "$1" "$CALLS"; then fail "$2: '$1' in: $(tr '\n' ' ' < "$CALLS")"; fi; }
stamp() { echo "DELU_STAMP=$1+20260102T0304Z.abc1234"; }

# --- the Linux release build and the Flatpak -----------------------------------------------------
version 0.2.0-beta.3
for args in "" "--release"; do
  # shellcheck disable=SC2086 # no argument, or one word
  built -- scripts/linux-flatpak.sh $args
  has "$(stamp 0.2.0-beta.3)" "linux-flatpak.sh $args"
  has DELU_APP_FEATURES=beta "linux-flatpak.sh $args on a numbered beta"
  hasnt personal-build "linux-flatpak.sh $args"
done
pass "linux-flatpak.sh with no flag or --release builds the release bundle, with the beta feature"
built -- scripts/linux-flatpak.sh --personal
has personal-build "linux-flatpak.sh --personal"
pass "linux-flatpak.sh builds a personal bundle only with --personal"
built -- scripts/linux-build.sh
has DELU_APP_FEATURES=beta "linux-build.sh on a numbered beta"
built DELU_APP_FEATURES=dev-proxy -- scripts/linux-build.sh
has DELU_APP_FEATURES=dev-proxy "a caller's features"
for v in 0.2.0 0.2.0-alpha.1; do
  version $v
  built -- scripts/linux-build.sh
  has "$(stamp $v)" "linux-build.sh $v"
  hasnt DELU_APP_FEATURES "linux-build.sh $v"
done
version 0.2.0-beta.3
built DELU_PRERELEASE=nightly.20260102 -- scripts/linux-build.sh
hasnt DELU_APP_FEATURES "a nightly from a beta tree"
pass "linux-build.sh adds the beta feature to a numbered beta only, and keeps a caller's"

# --- beta packages keep the number ----------------------------------------------------------------
for pair in "0.2.0-beta.3 0.2.0-beta.3 none" "0.1.0 0.1.0-beta beta"; do
  read -r source named prerelease <<<"$pair"
  version "$source"
  built -- scripts/beta-linux.sh
  has "$(stamp "$named")" "beta-linux.sh at $source"
  has DELU_APP_FEATURES=beta "beta-linux.sh at $source"
  built -- scripts/beta-mac.sh
  has "label=beta-mac $named prerelease=$prerelease" "beta-mac.sh at $source"
done
pass "beta-linux.sh and beta-mac.sh keep a numbered beta's number and mark a plain version"

# --- the Android APK ------------------------------------------------------------------------------
cp "$root/scripts/android-build.sh" "$repo/scripts/"
# Stand-ins: cargo records the feature list; a release build never gets near a key (ALLOW_UNSIGNED).
printf '#!/bin/sh\necho "$*" >> "$CALLS"\n' > "$work/home/.cargo/bin/cargo"
printf '#!/bin/sh\necho keychain >> "$CALLS"\nexit 1\n' > "$repo/scripts/android-keystore.sh"
chmod +x "$work/home/.cargo/bin/cargo" "$repo/scripts/android-keystore.sh"
# apk VARIANT [VAR=value…]: the cargo line a preflight of that variant runs.
apk() {
  : > "$CALLS"
  local variant=$1
  shift
  local signing=()
  [ "$variant" != release ] || signing=(ALLOW_UNSIGNED=1)
  env "$@" ${signing[@]+"${signing[@]}"} VARIANT="$variant" HOME="$work/home" ANDROID_HOME="$work" \
    ANDROID_NDK_HOME="$work" DELU_NO_QUEUE=1 DELU_BUILD_NUMBER=1 DELU_BUILD_ID=abc1234 \
    zsh "$repo/scripts/android-build.sh" --preflight >"$work/out.log" 2>&1 || true
}
runs() { grep -q -- "$1\$" "$CALLS" || fail "$2: no '$1' in: $(cat "$CALLS") / $(tail -3 "$work/out.log")"; }
version 0.2.0-beta.3
apk release
runs "--features beta" "a numbered beta's release APK"
hasnt keychain "the preflight"
apk debug
runs "--features perf-hud" "a numbered beta's debug APK"
apk debug DELU_APP_FEATURES=beta
runs "--features perf-hud,beta" "a debug APK asked for the beta feature"
apk release DELU_APP_FEATURES=voice
hasnt ndk "a feature the APK does not take"
version 0.2.0
apk release
runs "--locked" "a plain release APK"
hasnt -features "a plain release APK"
apk release DELU_APP_FEATURES=beta
runs "--features beta" "a plain version asked for the beta feature"
pass "android-build.sh takes the beta feature, and a numbered beta's release APK has it"

echo "test-packaging: all ok"
