#!/usr/bin/env bash
# The packaging scripts' rules: what each one builds without being told. Runs the real scripts in a
# throwaway checkout with stand-ins for docker, cargo and the build steps: no build, no container,
# no keychain.
set -euo pipefail
export PATH="$HOME/.cargo/bin:$PATH"
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/.." && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/delu-packaging-test.XXXXXX")
# The build-folder links the runs below leave in /tmp (scripts/lib/build-paths.sh) go with the work folder.
cleanup() {
  for l in "/tmp/delupad-$(id -u)"/*; do
    case $(readlink "$l") in "$work"/* | "$(cd "$work" && pwd -P)"/*) rm -f "$l" ;; esac
  done
  rm -rf "$work"
}
trap cleanup EXIT
fail() { echo "test-packaging: FAIL: $*" >&2; exit 1; }
pass() { echo "test-packaging: ok: $*"; }
# stub_server CHECKOUT: the real sync-server.sh, with a sync-worker-build.sh that writes a stand-in server.
stub_server() {
  mkdir -p "$1/scripts/lib"
  cp "$root/scripts/lib/sync-server.sh" "$1/scripts/lib/"
  cat >"$1/scripts/sync-worker-build.sh" <<'EOF'
#!/bin/sh
[ -z "${NO_WORKER_BUILD:-}" ] || exit 1
root=$(cd "$(dirname "$0")/.." && pwd)
. "$root/scripts/lib/sync-server.sh"
out=$root/crates/delu-sync-server/build
mkdir -p "$out" && cd "$out" && echo s >index.js && echo w >index_bg.wasm && delu_sync_commit "$root" >COMMIT || exit 1
if command -v shasum >/dev/null; then shasum -a 256 COMMIT index.js index_bg.wasm >SHA256SUMS; else /usr/bin/sha256sum COMMIT index.js index_bg.wasm >SHA256SUMS; fi
EOF
  chmod +x "$1/scripts/sync-worker-build.sh"
}
# server FILE WHAT FOLDER: every build recorded in FILE got the server in FOLDER.
server() {
  [ -s "$1" ] || fail "$2: no build was recorded"
  if grep -vqx -- ".*/$3" "$1"; then fail "$2: no sync server in: $(cat "$1")"; fi
}
# Nothing a caller exported may change what the scripts decide.
unset DELU_SYNC_SERVER_DIR DELU_APP_FEATURES DELU_PRERELEASE DELU_STAMP DELU_BUILD_ID DELU_BUILD_NUMBER \
  DELU_PERSONAL DELU_QUEUED DELU_QUEUE_LABEL VARIANT FORMAT ALLOW_UNSIGNED ABI

repo=$work/repo
mkdir -p "$repo/scripts/lib" "$repo/platforms/linux/flatpak" "$work/bin" "$work/home/.cargo/bin"
cp "$root/rust-toolchain.toml" "$repo/"
cp "$root/scripts/version.sh" "$root/scripts/linux-build.sh" "$root/scripts/linux-flatpak.sh" \
  "$root/scripts/beta-linux.sh" "$root/scripts/beta-mac.sh" "$repo/scripts/"
cp "$root/scripts/lib/channel.sh" "$root/scripts/lib/no-key-scan.sh" "$root/scripts/lib/build-paths.sh" "$repo/scripts/lib/"
cp "$root/platforms/linux/Dockerfile.release" "$root/platforms/linux/Dockerfile.flatpak" "$repo/platforms/linux/"
cp "$root/platforms/linux/flatpak/app.delu.pad.yml" "$repo/platforms/linux/flatpak/"
printf 'delu_run_queued() { return 0; }\n' > "$repo/scripts/local-env.sh"
printf '#!/bin/sh\necho "prerelease=${DELU_PRERELEASE:-none}" >> "$CALLS"\n' > "$repo/scripts/release.sh"
# The scripts run these by path.
chmod +x "$repo"/scripts/*.sh
version() { printf '[workspace.package]\nversion = "%s"\n' "$1" > "$repo/Cargo.toml"; }
stub_server "$repo"

# docker: answers the probes of linux-build.sh, records the build's environment and stops there.
cat > "$work/bin/docker" <<'EOF'
#!/bin/sh
case "$*" in
  info | "image inspect "*) exit 0 ;;
  *"uname -m") echo x86_64 ;;
  *"df -Pk /t") printf 'h\nx 1 1 99999999 1 /t\n' ;;
  *linux-release-container.sh*)
    for arg in "$@"; do
      case $arg in
        DELU_APP_FEATURES=* | DELU_STAMP=* | DELU_SYNC_SERVER_DIR=* | *:/sync-server:ro) echo "$arg" >> "$CALLS" ;;
      esac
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
done
pass "linux-flatpak.sh with no flag or --release builds the release bundle, with the beta feature"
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
version 0.2.0
built -- scripts/linux-build.sh
has DELU_SYNC_SERVER_DIR=/sync-server "a normal Linux build"
grep -q '/crates/delu-sync-server/build:/sync-server:ro$' "$CALLS" || fail "linux-build.sh does not mount the server it built: $(cat "$CALLS")"
# A finished server handed in is the one mounted, and one that does not match its sums is refused.
(cd "$repo" && scripts/sync-worker-build.sh)
mv "$repo/crates/delu-sync-server/build" "$work/handed"
built DELU_SYNC_SERVER_DIR="$work/handed" NO_WORKER_BUILD=1 -- scripts/linux-build.sh
has ".*/handed:/sync-server:ro" "a server handed in"
echo changed >"$work/handed/index.js"
built DELU_SYNC_SERVER_DIR="$work/handed" -- scripts/linux-build.sh
hasnt . "a handed-in server that does not match"
grep -q 'do not match its SHA256SUMS' "$work/out.log" || fail "no reason for the refusal: $(tail -3 "$work/out.log")"
built NO_WORKER_BUILD=1 -- scripts/linux-build.sh
hasnt . "a server that cannot be built"
grep -q 'could not be built' "$work/out.log" || fail "no reason for the stop: $(tail -3 "$work/out.log")"
version 0.2.0-beta.3
built -- scripts/linux-build.sh
has DELU_APP_FEATURES=beta "a beta Linux build"
has DELU_SYNC_SERVER_DIR=/sync-server "a beta Linux build"
pass "linux-build.sh mounts a checked sync server into a build, betas too, and stops without one"

# --- --reuse-binary: only a tarball of this build, and a numbered beta's with the beta feature ----
# The real package-linux.sh makes the tarballs, with stand-ins for the Linux tools around it.
pack=$work/pack
mkdir -p "$pack/platforms/linux" "$pack/scripts" "$pack/target/dist" "$pack/bin" "$pack/apps/delu-pad/assets/branding"
cp "$root/platforms/linux/package-linux.sh" "$root/platforms/linux/app.delu.pad.desktop" "$pack/platforms/linux/"
cp "$root/scripts/version.sh" "$pack/scripts/"
: >"$pack/LICENSE"; : >"$pack/THIRD_PARTY_NOTICES.md"; : >"$pack/THIRD_PARTY.md"
: >"$pack/target/dist/delu-pad"; : >"$pack/target/dist/delu"
tool() { printf '#!/bin/sh\n%s\n' "$2" >"$pack/bin/$1"; chmod +x "$pack/bin/$1"; }
tool uname 'case $1 in -s) echo Linux ;; *) echo x86_64 ;; esac'
tool cargo 'echo "${DELU_SYNC_SERVER_DIR:-none}" >>"$CALLS.server"; exit 0'
stub_server "$pack"
# shellcheck disable=SC2016 # the stand-in's own variables
tool magick 'for a in "$@"; do last=$a; done; : >"$last"'
tool ldd 'echo libc.so'
tool sha256sum 'echo "0  $1"'
# tarball VERSION COMMIT [VAR=value…]: package a release tarball into the checkout's dist folder.
tarball() {
  local v=$1 id=$2
  shift 2
  printf '[workspace.package]\nversion = "%s"\n' "$v" >"$pack/Cargo.toml"
  (cd "$pack" && env -u CARGO_TARGET_DIR "$@" PATH="$pack/bin:$PATH" DELU_DIST_DIR="$repo/target/dist/linux" \
    DELU_BUILD_ID="$id" DELU_BUILD_TIME=20260101T0000Z bash platforms/linux/package-linux.sh >"$work/out.log" 2>&1) \
    || fail "package-linux.sh did not pack: $(tail -5 "$work/out.log")"
}
reused() { grep -q "reusing binary tarball .*$1" "$work/out.log"; }
refused() {
  if reused ''; then fail "$1: it packed $(grep 'reusing binary' "$work/out.log")"; fi
  grep -q -- "$2" "$work/out.log" || fail "$1: no '$2' in: $(tail -3 "$work/out.log")"
}
: >"$CALLS.server"
tarball 0.2.0 abc1234
server "$CALLS.server" "package-linux.sh" crates/delu-sync-server/build
: >"$CALLS.server"
tarball 0.2.0-beta.3 abc1234 DELU_APP_FEATURES=beta
server "$CALLS.server" "package-linux.sh, beta" crates/delu-sync-server/build
pass "package-linux.sh builds with a sync server, a beta too"
rm -rf "$repo/target/dist/linux"
version 0.2.0-beta.3
mkdir -p "$repo/target/dist/linux"
tarball 0.2.0-beta.2 abc1234 DELU_APP_FEATURES=beta
tarball 0.2.0-beta.3 0ld5678 DELU_APP_FEATURES=beta
built -- scripts/linux-flatpak.sh --reuse-binary
refused "a tarball of another version or commit" "no tarball of this build"
tarball 0.2.0-beta.3 abc1234
built -- scripts/linux-flatpak.sh --reuse-binary
refused "a numbered beta's tarball without the beta feature" "without the beta feature"
tarball 0.2.0-beta.3 abc1234 DELU_APP_FEATURES=beta
built -- scripts/linux-flatpak.sh --reuse-binary
reused '0.2.0-beta.3+20260101T0000Z.abc1234-x86_64' || fail "this build's beta tarball was not reused: $(tail -3 "$work/out.log")"
rm -rf "$repo/target/dist/linux"
mkdir -p "$repo/target/dist/linux"
version 0.2.0
tarball 0.2.0 abc1234
built -- scripts/linux-flatpak.sh --reuse-binary
reused '0.2.0+20260101T0000Z.abc1234-x86_64' || fail "a plain version's tarball was not reused: $(tail -3 "$work/out.log")"
rm -rf "$repo/target/dist/linux"
pass "linux-flatpak.sh --reuse-binary takes only this build's tarball, with the beta feature on a numbered beta"

# --- the Mac package (scripts/release.sh) ---------------------------------------------------------
# A checkout of its own, tagged, so the signed path runs too. cargo records the build and stops it.
mac=$work/mac
mkdir -p "$mac/scripts/lib" "$work/machome/.cargo/bin"
cp "$root/scripts/release.sh" "$root/scripts/version.sh" "$mac/scripts/"
cp "$root/scripts/lib/channel.sh" "$root/scripts/lib/mac-links.sh" "$root/scripts/lib/build-paths.sh" "$mac/scripts/lib/"
printf 'delu_run_queued() { return 0; }\n' >"$mac/scripts/local-env.sh"
chmod +x "$mac"/scripts/*.sh
# The stand-in records the command line, and the rustflags it was started with in a file of their own.
cat >"$work/machome/.cargo/bin/cargo" <<'EOF'
#!/bin/sh
echo "$*" >>"$CALLS"
printf '%s\n' "$CARGO_ENCODED_RUSTFLAGS" >>"$CALLS.flags"
echo "${DELU_SYNC_SERVER_DIR:-none}" >>"$CALLS.server"
exit 1
EOF
chmod +x "$work/machome/.cargo/bin/cargo"
stub_server "$mac"
cp "$root/scripts/mac-app.sh" "$mac/scripts/"
# The built server is git-ignored, as in the real checkout: it does not make the tree dirty.
echo crates/delu-sync-server/build >"$mac/.gitignore"
# tagged VERSION: the checkout committed at that version and its tag.
tagged() {
  printf '[workspace.package]\nversion = "%s"\n' "$1" >"$mac/Cargo.toml"
  git -C "$mac" add -A
  git -C "$mac" -c user.name=t -c user.email=t@example.invalid commit -qm "$1"
  git -C "$mac" tag "v$1"
}
# The person's git settings (signing, hooks) stay out of the throwaway checkout.
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
git -C "$mac" init -q
# release IDENTITY [VAR=value…]: run release.sh up to its cargo build.
release() {
  local identity=$1
  shift
  : >"$CALLS"
  : >"$CALLS.server"
  (cd "$mac" && env "$@" SIGNING_IDENTITY="$identity" NOTARY_PROFILE=none MACOS_TARGET=aarch64-apple-darwin \
    HOME="$work/machome" DELU_NO_QUEUE=1 bash scripts/release.sh >"$work/out.log" 2>&1) || true
  grep -q '^build --profile dist' "$CALLS" || fail "release.sh did not reach the build: $(tail -3 "$work/out.log")"
}
beta_build() { grep -q -- '--features beta$' "$CALLS" || fail "$1: no beta feature in: $(cat "$CALLS")"; }
plain_build() { if grep -q -- '--features' "$CALLS"; then fail "$1: $(cat "$CALLS")"; fi; }
tagged 0.2.0-beta.3
release -
beta_build "release.sh, ad-hoc, on a numbered beta"
release "Developer ID Application: nobody"
beta_build "release.sh, signed, on a numbered beta"
release - DELU_PRERELEASE=nightly.20260102
plain_build "a nightly from a beta tree"
tagged 0.2.0
release -
plain_build "a plain version"
pass "release.sh builds a numbered beta with the beta feature"
release -
server "$CALLS.server" "release.sh" crates/delu-sync-server/build
release "Developer ID Application: nobody"
server "$CALLS.server" "release.sh, signed" crates/delu-sync-server/build
# A beta carries the server, built from its own commit: one left over from another commit is refused.
(cd "$mac" && scripts/sync-worker-build.sh)
mv "$mac/crates/delu-sync-server/build" "$work/older"
tagged 0.2.0-beta.4
release -
server "$CALLS.server" "release.sh, beta" crates/delu-sync-server/build
[ "$(cat "$mac/crates/delu-sync-server/build/COMMIT")" = "$(git -C "$mac" rev-parse HEAD)" ] \
  || fail "release.sh: the server in the package is not of the commit it was built from"
: >"$CALLS"
if (cd "$mac" && env DELU_SYNC_SERVER_DIR="$work/older" SIGNING_IDENTITY=- HOME="$work/machome" DELU_NO_QUEUE=1 \
  MACOS_TARGET=aarch64-apple-darwin bash scripts/release.sh >"$work/out.log" 2>&1); then fail "release.sh took a server of another commit"; fi
[ ! -s "$CALLS" ] || fail "release.sh built with a server of another commit: $(cat "$CALLS")"
grep -q 'was not built from this commit' "$work/out.log" || fail "no reason for the refusal: $(tail -3 "$work/out.log")"
: >"$CALLS"
if (cd "$mac" && env NO_WORKER_BUILD=1 SIGNING_IDENTITY=- DELU_PRERELEASE=nightly.20260102 HOME="$work/machome" DELU_NO_QUEUE=1 \
  MACOS_TARGET=aarch64-apple-darwin bash scripts/release.sh >"$work/out.log" 2>&1); then fail "release.sh went on without a sync server"; fi
[ ! -s "$CALLS" ] || fail "release.sh built without a sync server: $(cat "$CALLS")"
grep -q 'could not be built' "$work/out.log" || fail "no reason for the stop: $(tail -3 "$work/out.log")"
pass "release.sh builds with a sync server of its own commit, a beta too, and stops when it cannot have one"
: >"$CALLS.server"
(cd "$mac" && env HOME="$work/machome" DELU_NO_QUEUE=1 zsh scripts/mac-app.sh >"$work/out.log" 2>&1) || true
server "$CALLS.server" "mac-app.sh" crates/delu-sync-server/build
pass "mac-app.sh builds with a sync server"
unset GIT_CONFIG_GLOBAL GIT_CONFIG_NOSYSTEM

# --- build-machine paths: what the build is started with ------------------------------------------
# The rustflags the build gets, one per line. The home folder is the most general prefix and the target
# directory the most specific, because rustc takes the last prefix that matches.
rustflags() { tr '\037' '\n' < "$CALLS.flags" | head -n "${1:-1000}"; }
flag_line() { rustflags | grep -n -x -F -- "$1" | head -1 | cut -d: -f1; }
: > "$CALLS.flags"
release -
mkdir -p "$work/machome/with space/cargo"
home_flag="--remap-path-prefix=$work/machome=/build-home"
# The script names its root the way pwd does (no doubled slash from a TMPDIR that ends in one).
root_flag="--remap-path-prefix=$(cd "$mac" && pwd)=/delupad"
[ -n "$(flag_line "$home_flag")" ] || fail "release.sh: the home folder is not remapped: $(rustflags)"
[ -n "$(flag_line "$root_flag")" ] || fail "release.sh: the workspace is not remapped: $(rustflags)"
rustflags | grep -q -- '=/target$' || fail "release.sh: the target directory is not remapped"
rustflags | grep -q -- '=/cargo$' || fail "release.sh: CARGO_HOME is not remapped"
: > "$CALLS.flags"
release - RUSTFLAGS="-C target-cpu=native"
[ "$(rustflags 2 | tr '\n' ' ')" = "-C target-cpu=native " ] || fail "release.sh: a caller's RUSTFLAGS were lost or moved: $(rustflags 3 | tr '\n' ' ')"
: > "$CALLS.flags"
release - CARGO_ENCODED_RUSTFLAGS="$(printf -- '-C\037link-arg=-fuse-ld=lld')"
[ "$(rustflags 2 | tr '\n' ' ')" = "-C link-arg=-fuse-ld=lld " ] || fail "release.sh: a caller's CARGO_ENCODED_RUSTFLAGS were lost or moved"
: > "$CALLS.flags"
release - CARGO_HOME="$work/machome/with space/cargo"
rustflags | grep -qx -- "--remap-path-prefix=$work/machome/with space/cargo=/cargo" || fail "release.sh: a path with a space is not one flag: $(rustflags)"
pass "release.sh remaps the home folder, workspace, CARGO_HOME and target directory, last match most specific, keeping the caller's flags"

# The same function, called twice or from a script that another script runs, adds its flags once; C gets quoted words.
twice=$(HOME="$work/machome" CARGO_HOME="$work/machome/with space/cargo" bash -c '
  . "$1/scripts/lib/build-paths.sh"
  delu_remap_paths "$2" 2>/dev/null; first=$CARGO_ENCODED_RUSTFLAGS
  delu_remap_paths "$2" 2>/dev/null
  [ "$first" = "$CARGO_ENCODED_RUSTFLAGS" ] && printf "%s\n%s\n" "$CC_SHELL_ESCAPED_FLAGS" "$CFLAGS"
' _ "$root" "$mac")
case $twice in
  1$'\n'*"'-ffile-prefix-map=$work/machome/with space/cargo=/cargo'"*) ;;
  *) fail "build-paths.sh: the C flags are not shell-quoted words, or a second call changed the flags: $twice" ;;
esac
pass "delu_remap_paths is idempotent and gives the C compilers one quoted word per prefix"

# Strings no remap reaches name OUT_DIR (vendored OpenSSL's engines and modules folders), so the build folder is
# named by a link outside the home folder, its files in the target directory. A caller's own choice is kept.
folder() {
  env -u CARGO_BUILD_BUILD_DIR -u CARGO_TARGET_DIR -u DELU_REMAP_PATHS HOME="$work/machome" "$@" bash -c '
    . "$1/scripts/lib/build-paths.sh"
    delu_remap_paths "$2" 2>/dev/null &&
      printf "%s\n%s\n" "$CARGO_BUILD_BUILD_DIR" "$(cd "$CARGO_BUILD_BUILD_DIR" 2>/dev/null && pwd -P)"
  ' _ "$root" "$mac"
}
neutral=$(folder)
case $neutral in
  "/tmp/delupad-$(id -u)/"*[0-9]$'\n'"$(cd "$mac" && pwd -P)/target/build-dir") ;;
  *) fail "build-paths.sh: the build folder is not a neutral link into the target directory: $neutral" ;;
esac
[ "$(folder)" = "$neutral" ] || fail "build-paths.sh: a second run names another build folder, so it would rebuild"
case $(folder CARGO_BUILD_BUILD_DIR=/chosen) in
  "/chosen") ;;
  *) fail "build-paths.sh: a build folder the caller set was replaced" ;;
esac
pass "delu_remap_paths names the build folder neutrally and keeps its files in the target directory"

# --clang (the NDK): the C maps go in the driver's environment and not in CFLAGS, where a library that records its
# compiler line (OpenSSL) would carry the paths. A folder with a space cannot be written there and is left out.
drv=$(HOME="$work/machome" CARGO_HOME="$work/machome/with space/cargo" bash -c '
  . "$1/scripts/lib/build-paths.sh"
  delu_remap_paths "$2" --clang 2>/dev/null
  printf "%s|%s" "${CFLAGS:-}" "$CCC_OVERRIDE_OPTIONS"
' _ "$root" "$mac")
case $drv in
  "|"*"+-ffile-prefix-map=$work/machome=/build-home"*) ;;
  *) fail "build-paths.sh --clang: the C maps are not in CCC_OVERRIDE_OPTIONS alone: $drv" ;;
esac
case $drv in *"with space"*) fail "build-paths.sh --clang: a folder with a space is in CCC_OVERRIDE_OPTIONS: $drv" ;; esac
pass "delu_remap_paths --clang keeps the C maps out of CFLAGS"

# A folder inside another folder is remapped after it, whichever the script names first: the home folder holds
# the workspace, which holds the target directory (and an SDK may even hold the workspace).
nested=$(HOME="$work" ANDROID_HOME="$work" bash -c '
  . "$1/scripts/lib/build-paths.sh"
  delu_remap_paths "$2" 2>/dev/null
  printf "%s" "$CARGO_ENCODED_RUSTFLAGS" | tr "\037" "\n" | sed -n "s/^--remap-path-prefix=.*=//p" | grep -vx /build-dir | tr "\n" " "
' _ "$root" "$mac")
case $nested in
  "/build-home /android-sdk /build-home /android-sdk /delupad /delupad /rustup"* | "/build-home /android-sdk"*" /delupad "*"/target"*) ;;
  *) fail "build-paths.sh: nested prefixes are not shortest first: $nested" ;;
esac
case $nested in
  *"/delupad"*"/target"*) ;;
  *) fail "build-paths.sh: the target directory prefix does not come after the workspace's: $nested" ;;
esac

# No PowerShell here: the Windows script's rule is read, not run.
grep -q "SHA256SUMS" "$root/platforms/windows/package-windows.ps1" && grep -q '\$env:DELU_SYNC_SERVER_DIR = \$server' "$root/platforms/windows/package-windows.ps1" \
  || fail "package-windows.ps1 no longer takes a checked sync server"
pass "package-windows.ps1 asks for a checked sync server (read, not run)"
# The web and Android builds neither build nor carry it.
if grep -nE 'sync-server\.sh|DELU_SYNC_SERVER_DIR|sync-worker-build' "$root/platforms/web/build.sh" "$root/scripts/android-build.sh"; then
  fail "the web or Android build handles the sync server"
fi
pass "the web and Android builds leave the sync server out"

# Every packaging script remaps, scans what it hands out, or both; a script that stops doing so fails here.
for script in scripts/release.sh scripts/mac-app.sh scripts/linux-build.sh scripts/linux-flatpak.sh scripts/android-build.sh \
  platforms/web/build.sh platforms/linux/package-appimage.sh scripts/linux-release-container.sh scripts/sync-worker-build.sh; do
  case $script in
    scripts/linux-build.sh | scripts/linux-flatpak.sh | platforms/linux/package-appimage.sh) want='delu_build_paths_scan' ;;
    scripts/linux-release-container.sh) want='delu_remap_paths' ;;
    *) want='delu_remap_paths delu_build_paths_scan' ;;
  esac
  for fn in $want; do
    grep -q "^[^#]*$fn " "$root/$script" || fail "$script does not call $fn (scripts/lib/build-paths.sh)"
  done
  grep -q 'lib/build-paths.sh\|/build-paths.sh' "$root/$script" || fail "$script does not source scripts/lib/build-paths.sh"
done
# beta-mac.sh and beta-linux.sh are only wrappers: they exec the two scripts above.
grep -q 'exec scripts/release.sh' "$root/scripts/beta-mac.sh" || fail "beta-mac.sh no longer goes through release.sh"
grep -q 'linux-build.sh' "$root/scripts/beta-linux.sh" || fail "beta-linux.sh no longer goes through linux-build.sh"
pass "every packaging script remaps or scans through scripts/lib/build-paths.sh, and the beta scripts go through them"

# The gate, through the helper the scripts call, with the real guard: a planted path fails, a clean file passes, nothing fails.
(cd "$root" && cargo build -q -p xtask --locked)
gate=$work/gate
mkdir -p "$gate"
printf 'panic at /delupad/crates/x/src/lib.rs and /cargo/registry/src/index.crates.io-1/y/src/z.rs\n' > "$gate/clean.txt"
printf 'panic at /Users/someone/.cargo/registry/src/index.crates.io-1/y/src/z.rs\n' > "$gate/planted.txt"
scan() { (. "$root/scripts/lib/build-paths.sh"; delu_build_paths_scan "$root" "$@" >"$work/scan.log" 2>&1); }
scan "$gate/clean.txt" || fail "the build-path scan refused a clean file: $(tail -3 "$work/scan.log")"
if scan "$gate/planted.txt"; then fail "the build-path scan passed a planted /Users path"; fi
if scan; then fail "the build-path scan passed with no file to scan"; fi
if scan "$gate/missing.txt"; then fail "the build-path scan passed a file that does not exist"; fi
pass "the build-path scan fails on a planted path, on no file and on a missing file, and passes a clean one"

# The real sync-worker-build.sh, with a stand-in worker-build: a server that names a path of the build machine gets
# no checksum list, so no package takes it (the app holds the files compressed, where no later scan reads them).
made=$work/worker
mkdir -p "$made/scripts/lib" "$made/crates/delu-sync-server" "$made/target/debug" "$work/workerhome/.cargo/bin"
cp "$root/scripts/sync-worker-build.sh" "$made/scripts/"
cp "$root/scripts/lib/sync-server.sh" "$root/scripts/lib/build-paths.sh" "$made/scripts/lib/"
printf 'delu_run_queued() { return 0; }\n' >"$made/scripts/local-env.sh"
printf '#!/bin/sh\nexec "%s" "$@"\n' "$root/scripts/xtask.sh" >"$made/scripts/xtask.sh"
: >"$made/target/debug/xtask"
printf '[[package]]\nname = "worker"\nversion = "1.0.0"\n' >"$made/Cargo.lock"
chmod +x "$made"/scripts/*.sh "$made/target/debug/xtask"
cat >"$work/workerhome/.cargo/bin/worker-build" <<'EOF'
#!/bin/sh
[ "$1" != --version ] || { echo 'worker-build 1.0.0'; exit 0; }
mkdir -p build && echo "$PAYLOAD" >build/index.js && echo w >build/index_bg.wasm
EOF
chmod +x "$work/workerhome/.cargo/bin/worker-build"
printf '#!/bin/sh\nexit 0\n' >"$work/workerhome/.cargo/bin/cargo"
chmod +x "$work/workerhome/.cargo/bin/cargo"
worker() {
  (cd "$made" && env -u CARGO_TARGET_DIR PAYLOAD="$1" HOME="$work/workerhome" DELU_NO_QUEUE=1 \
    sh scripts/sync-worker-build.sh >"$work/out.log" 2>&1)
}
worker 'panic at /delupad/crates/x/src/lib.rs' || fail "sync-worker-build.sh refused a clean server: $(tail -5 "$work/out.log")"
grep -q ' COMMIT$' "$made/crates/delu-sync-server/build/SHA256SUMS" || fail "sync-worker-build.sh does not list the commit"
if worker 'panic at /Users/someone/.cargo/registry/src/y/src/z.rs'; then fail "sync-worker-build.sh passed a server with a /Users path"; fi
[ ! -e "$made/crates/delu-sync-server/build/SHA256SUMS" ] || fail "sync-worker-build.sh listed a server with a /Users path"
pass "sync-worker-build.sh records the commit and lists no server that names a build-machine path"

# --- beta packages keep the number ----------------------------------------------------------------
for pair in "0.2.0-beta.3 0.2.0-beta.3 none" "0.1.0 0.1.0-beta beta"; do
  read -r source named prerelease <<<"$pair"
  version "$source"
  built -- scripts/beta-linux.sh
  has "$(stamp "$named")" "beta-linux.sh at $source"
  has DELU_APP_FEATURES=beta "beta-linux.sh at $source"
  built -- scripts/beta-mac.sh
  has "prerelease=$prerelease" "beta-mac.sh at $source"
done
pass "beta-linux.sh and beta-mac.sh keep a numbered beta's number and mark a plain version"

# --- the Mac binary's linked libraries ------------------------------------------------------------
# release.sh runs mac_links_ok on the app and the delu tool before signing; the check runs here with a
# stand-in otool.
links=$work/links
mkdir -p "$links/bin"
cat > "$links/bin/otool" <<'EOF'
#!/bin/sh
# otool -L BINARY: a header, then one indented line per link in $LINKS.
printf '%s:\n' "$2"
while IFS= read -r lib; do printf '\t%s (compatibility version 1.0.0)\n' "$lib"; done < "$LINKS"
EOF
chmod +x "$links/bin/otool"
# mac_links BINARY LINK…: run the check on a binary linking these libraries; its result is the status.
mac_links() {
  local binary=$1
  shift
  printf '%s\n' "$@" > "$links/list"
  (
    PATH="$links/bin:$PATH"
    LINKS="$links/list"
    export PATH LINKS
    # shellcheck source=/dev/null
    . "$root/scripts/lib/mac-links.sh"
    mac_links_ok "$binary"
  )
}
mac_links "$links/delu-pad" /System/Library/Frameworks/AppKit.framework/Versions/C/AppKit /usr/lib/libSystem.B.dylib \
  || fail "a binary linking only macOS libraries was refused"
if mac_links "$links/delu-pad" /System/Library/Frameworks/AppKit.framework/Versions/C/AppKit \
  /opt/homebrew/opt/openssl@4/lib/libssl.4.dylib; then
  fail "a binary linking Homebrew's OpenSSL passed"
fi
if mac_links "$links/delu-pad" @rpath/Sparkle.framework/Versions/B/Sparkle; then
  fail "a binary linking a framework by rpath passed"
fi
pass "mac_links_ok takes macOS's libraries and refuses anything else"

# --- the Android APK ------------------------------------------------------------------------------
cp "$root/scripts/android-build.sh" "$repo/scripts/"
# Stand-ins: cargo records the feature list; a release build never gets near a key (ALLOW_UNSIGNED).
printf '#!/bin/sh\necho "$*" >> "$CALLS"\nprintf "%%s\\n" "$CARGO_ENCODED_RUSTFLAGS" >> "$CALLS.flags"\n' > "$work/home/.cargo/bin/cargo"
chmod +x "$work/home/.cargo/bin/cargo"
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
apk debug
hasnt beta "a numbered beta's debug APK"
apk debug DELU_APP_FEATURES=beta
runs ",beta" "a debug APK asked for the beta feature, beside its own"
apk release DELU_APP_FEATURES=nonsense
hasnt ndk "a feature the APK does not take"
version 0.2.0
apk release
runs "--locked" "a plain release APK"
hasnt -features "a plain release APK"
apk release DELU_APP_FEATURES=beta
runs "--features beta" "a plain version asked for the beta feature"
pass "android-build.sh takes the beta feature, and a numbered beta's release APK has it"
: > "$CALLS.flags"
apk release
tr '\037' '\n' < "$CALLS.flags" | grep -q -- "--remap-path-prefix=$(cd "$repo" && pwd -P)=/delupad" || fail "android-build.sh does not remap the workspace: $(cat "$CALLS.flags")"
tr '\037' '\n' < "$CALLS.flags" | grep -q -- "--remap-path-prefix=$work=/android-ndk" || fail "android-build.sh does not remap the NDK"
pass "android-build.sh remaps the workspace and the NDK for cargo-ndk"
# --clean takes the generated provider key out of every place a build may have left it.
keys=("$repo"/target{,/build-dir}/aarch64-linux-android/debug/build/delu-pad-0/out/personal_key.rs)
for key in "${keys[@]}"; do mkdir -p "${key%/*}" && : >"$key"; done # nonempty-array
printf '#!/bin/sh\necho "${CARGO_BUILD_BUILD_DIR:-}" >>"$CALLS.places"\n' >"$work/home/.cargo/bin/cargo"
env -u CARGO_BUILD_BUILD_DIR -u CARGO_TARGET_DIR HOME="$work/home" DELU_NO_QUEUE=1 \
  zsh "$repo/scripts/android-build.sh" --clean >"$work/out.log" 2>&1 || fail "android-build.sh --clean failed: $(tail -3 "$work/out.log")"
for key in "${keys[@]}"; do [ ! -e "$key" ] || fail "android-build.sh --clean left $key"; done # nonempty-array
grep -q '/target/build-dir$' "$CALLS.places" || fail "android-build.sh --clean did not clean the build folder: $(cat "$CALLS.places")"
pass "android-build.sh --clean removes the personal key from the target directory and its build folder"
grep -q 'delu_remap_paths "$root" --clang' "$here/android-build.sh" || fail "android-build.sh does not use the clang form (the NDK's compiler records no maps in its compiler line)"
pass "android-build.sh keeps the C maps out of CFLAGS"

# --- the AppImage's no-key check ------------------------------------------------------------------
# The real package-appimage.sh and the real guard; stand-ins for the Linux tools around them.
(cd "$root" && cargo build -q -p xtask --locked)
img=$work/appimage
mkdir -p "$img/platforms/linux" "$img/scripts/lib" "$img/target/debug" "$img/bin" "$img/apps"
cp "$root/platforms/linux/package-appimage.sh" "$root/platforms/linux/app.delu.pad.desktop" \
  "$root/platforms/linux/AppRun" "$img/platforms/linux/"
cp "$root/scripts/lib/no-key-scan.sh" "$root/scripts/lib/build-paths.sh" "$img/scripts/lib/"
cp "$root/scripts/version.sh" "$img/scripts/"
printf '[workspace.package]\nversion = "0.2.0-beta.3"\n' > "$img/Cargo.toml"
: > "$img/LICENSE"; : > "$img/THIRD_PARTY_NOTICES.md"; : > "$img/THIRD_PARTY.md"
printf '#!/bin/sh\nexec "%s" "$@"\n' "$root/scripts/xtask.sh" > "$img/scripts/xtask.sh"
: > "$img/target/debug/xtask"
chmod +x "$img/scripts/xtask.sh" "$img/target/debug/xtask"
stand_in() { printf '#!/bin/sh\n%s\n' "$2" > "$img/bin/$1"; chmod +x "$img/bin/$1"; }
stand_in uname 'case $1 in -s) echo Linux ;; *) echo x86_64 ;; esac'
# cargo builds nothing here; the guard itself asks it for the workspace's metadata.
stand_in cargo 'case $1 in metadata) exec "'"$(command -v cargo)"'" "$@" ;; build) echo "${DELU_SYNC_SERVER_DIR:-none}" >>"$CALLS.server" ;; esac'
stub_server "$img"
stand_in convert 'exit 0'
stand_in install 'exit 0'
stand_in sha256sum 'cat >/dev/null 2>&1; echo "0  $1"'
stand_in readelf 'echo X86-64'
stand_in ldd 'echo libc.so'
stand_in objdump 'echo "x (GLIBC_2.34)"'
stand_in cp 'case $* in *"/usr/share/X11/locale"*) exit 0 ;; esac; exec /bin/cp "$@"'
# linuxdeploy: writes an "AppImage" that unpacks to the desktop entry and $PAYLOAD as the app.
cat > "$img/linuxdeploy" <<'EOF'
#!/bin/sh
while [ $# -gt 0 ]; do [ "$1" != --desktop-file ] || desktop=$2; shift; done
cp "$desktop" "$OUTPUT.desktop-entry"
cat > "$OUTPUT" <<'IMAGE'
#!/bin/sh
case $1 in
  --appimage-extract)
    mkdir -p squashfs-root/usr/bin
    cp "$0.desktop-entry" squashfs-root/app.delu.pad.desktop
    printf '#!/bin/sh\n' > squashfs-root/AppRun
    printf '#!/bin/sh\necho delu 0\n' > squashfs-root/usr/bin/delu
    printf '%s\n' "$PAYLOAD" > squashfs-root/usr/bin/delu-pad
    chmod +x squashfs-root/AppRun squashfs-root/usr/bin/*
    ;;
  *) echo 'delu 0' ;;
esac
IMAGE
EOF
stand_in curl 'while [ "$1" != -o ]; do shift; done; cp "'"$img"'/linuxdeploy" "$2"'
# appimage PAYLOAD [VAR=value…]: package with PAYLOAD as the delu-pad binary inside.
appimage() {
  local payload=$1
  shift
  rm -rf "$img/out"
  (cd "$img" && env -u CARGO_TARGET_DIR "$@" PAYLOAD="$payload" PATH="$img/bin:$PATH" DELU_DIST_DIR="$img/out" \
    DELU_BUILD_ID=abc1234 DELU_BUILD_TIME=20260102T0304Z bash platforms/linux/package-appimage.sh >"$work/out.log" 2>&1)
}
packed() { compgen -G "$img/out/*.AppImage" >/dev/null; }
: >"$CALLS.server"
appimage clean && packed || fail "a clean AppImage did not package: $(tail -5 "$work/out.log")"
server "$CALLS.server" "package-appimage.sh" crates/delu-sync-server/build
: >"$CALLS.server"
appimage clean DELU_APP_FEATURES=beta && packed || fail "a beta AppImage did not package: $(tail -5 "$work/out.log")"
server "$CALLS.server" "package-appimage.sh, beta" crates/delu-sync-server/build
if appimage delu-personal-build-marker; then fail "an AppImage with a personal-build marker passed"; fi
if packed; then fail "the AppImage that failed the check was left behind"; fi
if appimage find-generic-password DELU_APP_FEATURES=beta; then fail "a beta AppImage with the dev-key reader passed"; fi
appimage delu-personal-build-marker DELU_PERSONAL=1 && packed || fail "a personal AppImage was refused: $(tail -5 "$work/out.log")"
pass "package-appimage.sh runs the no-key check on what is inside the AppImage"

echo "test-packaging: all ok"
