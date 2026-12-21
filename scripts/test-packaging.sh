#!/usr/bin/env bash
# The packaging scripts' rules: what each one builds without being told. Runs the real scripts in a
# throwaway checkout with stand-ins for docker, cargo and the build steps: no build, no container,
# no keychain.
set -euo pipefail
export PATH="$HOME/.cargo/bin:$PATH"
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
cp "$root/scripts/lib/channel.sh" "$root/scripts/lib/no-key-scan.sh" "$root/scripts/lib/build-paths.sh" "$repo/scripts/lib/"
cp "$root/platforms/linux/Dockerfile.release" "$root/platforms/linux/Dockerfile.flatpak" "$repo/platforms/linux/"
cp "$root/platforms/linux/flatpak/app.delu.pad.yml" "$repo/platforms/linux/flatpak/"
: > "$repo/scripts/cargo-cache.sh"
printf 'delu_run_queued() { return 0; }\n' > "$repo/scripts/local-env.sh"
printf '#!/bin/sh\necho personal-build >> "$CALLS"\nexit 1\n' > "$repo/scripts/linux-personal.sh"
printf '#!/bin/sh\necho "prerelease=${DELU_PRERELEASE:-none}" >> "$CALLS"\n' > "$repo/scripts/release.sh"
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
tool cargo 'exit 0'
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
: >"$mac/scripts/cargo-cache.sh"
printf 'delu_run_queued() { return 0; }\n' >"$mac/scripts/local-env.sh"
chmod +x "$mac"/scripts/*.sh
# The stand-in records the command line, and the rustflags it was started with in a file of their own.
cat >"$work/machome/.cargo/bin/cargo" <<'EOF'
#!/bin/sh
echo "$*" >>"$CALLS"
printf '%s\n' "$CARGO_ENCODED_RUSTFLAGS" >>"$CALLS.flags"
exit 1
EOF
chmod +x "$work/machome/.cargo/bin/cargo"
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
pass "release.sh builds a numbered beta with the beta feature, sync greyed out"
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
  printf "%s" "$CARGO_ENCODED_RUSTFLAGS" | tr "\037" "\n" | sed -n "s/^--remap-path-prefix=.*=//p" | tr "\n" " "
' _ "$root" "$mac")
case $nested in
  "/build-home /android-sdk /build-home /android-sdk /delupad /delupad /rustup"* | "/build-home /android-sdk"*" /delupad "*"/target"*) ;;
  *) fail "build-paths.sh: nested prefixes are not shortest first: $nested" ;;
esac
case $nested in
  *"/delupad"*"/target"*) ;;
  *) fail "build-paths.sh: the target directory prefix does not come after the workspace's: $nested" ;;
esac

# Every packaging script remaps, scans what it hands out, or both; a script that stops doing so fails here.
for script in scripts/release.sh scripts/mac-app.sh scripts/linux-build.sh scripts/linux-flatpak.sh scripts/android-build.sh \
  platforms/web/build.sh platforms/linux/package-appimage.sh scripts/linux-release-container.sh; do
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
stand_in cargo 'case $1 in metadata) exec "'"$(command -v cargo)"'" "$@" ;; esac'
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
appimage clean && packed || fail "a clean AppImage did not package: $(tail -5 "$work/out.log")"
if appimage delu-personal-build-marker; then fail "an AppImage with a personal-build marker passed"; fi
if packed; then fail "the AppImage that failed the check was left behind"; fi
if appimage find-generic-password DELU_APP_FEATURES=beta; then fail "a beta AppImage with the dev-key reader passed"; fi
appimage delu-personal-build-marker DELU_PERSONAL=1 && packed || fail "a personal AppImage was refused: $(tail -5 "$work/out.log")"
pass "package-appimage.sh runs the no-key check on what is inside the AppImage"

# --- cicd/release-native.yaml (the DAG's own step text, never the DAG) ------------------------------
dag=$root/cicd/release-native.yaml
# step NAME: the run block of one step.
step() {
  awk -v name="  - name: $1" '
    $0 == name { found = 1; next }
    found && /^  - name:/ { exit }
    found && /^    run: \|/ { body = 1; next }
    body && (/^      / || /^$/) { print substr($0, 7); next }
    body { exit }
  ' "$dag"
}
grep -qx 'shell: /bin/bash -eo pipefail' "$dag" || fail "the DAG's shell changed: run its step with that"
ci=$work/dag
mkdir -p "$ci/scripts" "$ci/dist-release.old" "$ci/dist-release.beta" "$ci/dist-release.halfbeta"
: >"$ci/dist-release.old/delu-pad-0.2.0+20260101T0000Z-macos-arm64.dmg"
: >"$ci/dist-release.beta/delu-pad-0.2.0-beta.3+20260101T0000Z-macos-arm64.dmg"
: >"$ci/dist-release.halfbeta/delu-pad-0.2.0-beta.3+20260101T0000Z-macos-arm64.dSYM.zip"
printf '#!/bin/sh\nmkdir dist-release.AAAnew\n' >"$ci/scripts/release.sh"
chmod +x "$ci/scripts/release.sh"
touch -t 202601010000 "$ci"/dist-release.*
script=$(step macos-app)
[ -n "$script" ] || fail "no macos-app step in the DAG"
(cd "$ci" && /bin/bash -eo pipefail -c "$script") || fail "the macos-app step failed"
[ ! -e "$ci/dist-release.old" ] || fail "the earlier package was not cleared"
[ -f "$ci/dist-release.beta/delu-pad-0.2.0-beta.3+20260101T0000Z-macos-arm64.dmg" ] \
  || fail "a finished numbered beta was deleted"
[ -d "$ci/dist-release.halfbeta" ] || fail "a numbered beta being packaged was deleted"
# The later steps look at the package just made, whatever its random name sorts as.
pick=$(step sizes-macos | grep -m1 'out=' || true)
pick=${pick:-$(grep -m1 'out=\$(ls -td' "$dag")}
# shellcheck disable=SC2154 # the DAG's own line sets out
(cd "$ci" && eval "${pick#"${pick%%[! ]*}"}" && [ "${out%/}" = dist-release.AAAnew ]) \
  || fail "the later steps do not take the newest package: $pick"
[ "$(grep -c 'out=\$(ls ' "$dag")" = "$(grep -c 'out=\$(ls -td' "$dag")" ] \
  || fail "a step still picks a package by name"
# The entitlements the DAG asks for are the ones the app is sealed with; voice is off, so no microphone.
keys=$(step sandbox-entitlements-macos | sed -n 's/^for key in \(.*\); do$/\1/p')
[ -n "$keys" ] || fail "no entitlement list in the DAG"
for key in $keys; do
  grep -q "<key>com.apple.security.$key</key>" "$root/platforms/macos/delu-pad.entitlements" \
    || fail "the DAG asks for com.apple.security.$key, which the app does not have"
done
pass "release-native.yaml keeps numbered betas and asks only for entitlements the app has"

echo "test-packaging: all ok"
