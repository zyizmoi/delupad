#!/usr/bin/env bash
# Local tests for platforms/beta-host/install.sh against a throwaway
# file server on 127.0.0.1 (docs/beta/hosting.md). Builds a tiny fake
# Delupad.app disk image, serves it with a generated SHA256SUMS, and
# runs the real installer against it: happy path, bad hash, wrong arch,
# and Delupad already running. Nothing leaves this machine, and the
# server and fake processes started here are stopped again.
set -euo pipefail
export PATH="$HOME/.cargo/bin:$PATH"
cd "$(dirname "${BASH_SOURCE[0]}")/.."

fail() { echo "test-beta-host: FAIL: $*" >&2; exit 1; }
pass() { echo "test-beta-host: ok: $*"; }

# The download prefix is written twice, in the installer's BASE_URL default (read by the scripts
# through scripts/lib/beta-host.sh) and in the Worker (worker/src/host.ts). They must agree.
. scripts/lib/beta-host.sh
beta_host_load
WORKER_PREFIX=$(sed -n 's/^export const DOWNLOADS_PREFIX = "\(.*\)";$/\1/p' platforms/beta-host/worker/src/host.ts)
[ -n "$WORKER_PREFIX" ] || fail "could not read DOWNLOADS_PREFIX from platforms/beta-host/worker/src/host.ts"
[ "$WORKER_PREFIX" = "$BETA_PATH_PREFIX" ] || fail "the Worker serves under $WORKER_PREFIX but install.sh downloads from $BETA_BASE_URL"
case $BETA_BASE_URL in https://beta.example.com/*) ;; *) fail "install.sh's default base is $BETA_BASE_URL, not on beta.example.com" ;; esac
pass "install.sh and the Worker agree on the download prefix $BETA_PATH_PREFIX"

case $(uname -m) in
  arm64 | aarch64) HOST_ARCH=arm64; OTHER_ARCH=x86_64 ;;
  x86_64) HOST_ARCH=x86_64; OTHER_ARCH=arm64 ;;
  *) fail "unsupported host arch $(uname -m)" ;;
esac

WORK=$(mktemp -d "${TMPDIR:-/tmp}/delu-beta-host-test.XXXXXX")
SERVER_PID=""
FAKE_PID=""
cleanup() {
  [ -n "$FAKE_PID" ] && kill "$FAKE_PID" 2>/dev/null || true
  [ -n "$SERVER_PID" ] && kill "$SERVER_PID" 2>/dev/null || true
  rm -rf "$WORK"
}
trap cleanup EXIT INT TERM

# --- fixture app and disk images -------------------------------------------
APP="$WORK/fixture/Delupad.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp /bin/sleep "$APP/Contents/MacOS/delu-pad"
cp /bin/sleep "$APP/Contents/MacOS/delu"
chmod +x "$APP/Contents/MacOS/delu"
chmod +x "$APP/Contents/MacOS/delu-pad"
cat >"$APP/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Delupad</string>
<key>CFBundleIdentifier</key><string>app.delu.pad</string>
<key>CFBundleExecutable</key><string>delu-pad</string>
<key>CFBundlePackageType</key><string>APPL</string>
</dict></plist>
PLIST
codesign --force --sign - --deep "$APP" >/dev/null 2>&1 || fail "could not ad-hoc sign the fixture app"
codesign --verify --deep --strict "$APP" >/dev/null 2>&1 || fail "fixture app signature does not verify"

VERSION=0.2.0-beta.1
# The server mirrors the host: everything sits under the download prefix.
PUB="$WORK/server$BETA_PATH_PREFIX"
SRV="$PUB/releases/$VERSION"
mkdir -p "$SRV"
NAME_HOST="delu-pad-$VERSION+20261213T0000Z-macos-$HOST_ARCH-unsigned.dmg"
NAME_OTHER="delu-pad-$VERSION+20261213T0000Z-macos-$OTHER_ARCH-unsigned.dmg"
# Laid out through the real packaging path (make-dmg.sh writes the .DS_Store
# window): beta-upload.sh refuses a disk image without the layout, dry-run too.
platforms/macos/make-dmg.sh "$APP" "$SRV/$NAME_HOST" >/dev/null 2>&1 || fail "could not create the fixture disk image"
cp "$SRV/$NAME_HOST" "$SRV/$NAME_OTHER"

write_sums() {
  # $1 = extra line to include ("host", "other" or "both"); writes SHA256SUMS
  local sums="$PUB/SHA256SUMS" sum_host sum_other
  sum_host=$(shasum -a 256 "$SRV/$NAME_HOST" | awk '{print $1}')
  sum_other=$(shasum -a 256 "$SRV/$NAME_OTHER" | awk '{print $1}')
  : >"$sums"
  case $1 in
    host | both) printf '%s  releases/%s/%s\n' "$sum_host" "$VERSION" "$NAME_HOST" >>"$sums" ;;
  esac
  case $1 in
    other | both) printf '%s  releases/%s/%s\n' "$sum_other" "$VERSION" "$NAME_OTHER" >>"$sums" ;;
  esac
}
write_sums both

# --- local file server -------------------------------------------------------
PORT=$(AUTO_PORT=1 scripts/port-check.sh 8947 beta-host-test 2>/dev/null) || fail "no free port for the test server"
python3 -m http.server "$PORT" --bind 127.0.0.1 --directory "$WORK/server" >"$WORK/server.log" 2>&1 &
SERVER_PID=$!
BASE="http://127.0.0.1:$PORT$BETA_PATH_PREFIX"
for _ in $(seq 1 50); do
  curl -fsS "$BASE/SHA256SUMS" >/dev/null 2>&1 && break
  sleep 0.1
done
curl -fsS "$BASE/SHA256SUMS" >/dev/null 2>&1 || fail "test server did not come up on $BASE"

run_installer() {
  # $1 = dest dir, $2 = arch; output on stdout+stderr, exit code preserved
  env DELU_BETA_URL="$BASE" DELU_BETA_DEST="$1" DELU_BETA_ARCH="$2" sh platforms/beta-host/install.sh
}

# --- happy path --------------------------------------------------------------
DEST="$WORK/dest-happy"
OUT=$(run_installer "$DEST" "$HOST_ARCH" 2>&1) || fail "happy path failed: $OUT"
[ -x "$DEST/Delupad.app/Contents/MacOS/delu-pad" ] || fail "happy path did not install Delupad.app into $DEST"
printf '%s' "$OUT" | grep -q "Delupad is installed" || fail "happy path output did not say Delupad is installed: $OUT"
printf '%s' "$OUT" | grep -q "macos-$HOST_ARCH-" || fail "happy path picked the wrong arch: $OUT"
pass "installs the $HOST_ARCH build into a fresh folder and says so"

# --- bad hash (an existing install stays untouched) -------------------------
cp "$PUB/SHA256SUMS" "$WORK/SHA256SUMS.good"
sed -i '' 's/^[0-9a-f]\{64\}/0000000000000000000000000000000000000000000000000000000000000000/' "$PUB/SHA256SUMS"
DEST="$WORK/dest-badhash"
mkdir -p "$DEST/Delupad.app/Contents/MacOS"
printf 'old copy\n' >"$DEST/Delupad.app/Contents/MacOS/OLD-MARKER"
if OUT=$(run_installer "$DEST" "$HOST_ARCH" 2>&1); then fail "bad-hash run unexpectedly succeeded: $OUT"; fi
printf '%s' "$OUT" | grep -q "does not match SHA256SUMS" || fail "bad-hash run gave the wrong message: $OUT"
[ -f "$DEST/Delupad.app/Contents/MacOS/OLD-MARKER" ] || fail "bad-hash run touched the existing install"
cp "$WORK/SHA256SUMS.good" "$PUB/SHA256SUMS"
pass "refuses a download whose hash does not match and leaves the old copy in place"

# --- replacing an existing install -------------------------------------------
DEST="$WORK/dest-replace"
mkdir -p "$DEST/Delupad.app/Contents/MacOS"
printf 'old copy\n' >"$DEST/Delupad.app/Contents/MacOS/OLD-MARKER"
OUT=$(run_installer "$DEST" "$HOST_ARCH" 2>&1) || fail "replace run failed: $OUT"
[ -x "$DEST/Delupad.app/Contents/MacOS/delu-pad" ] || fail "replace run did not install the new app"
[ ! -e "$DEST/Delupad.app/Contents/MacOS/OLD-MARKER" ] || fail "replace run left the old copy's files behind"
for leftover in "$DEST"/.Delupad.app.*; do [ -e "$leftover" ] && fail "replace run left staging or backup behind: $leftover"; done
pass "replaces an existing install and leaves no staging or backup behind"

# --- no build for this arch --------------------------------------------------
write_sums host
if [ "$HOST_ARCH" = arm64 ]; then WANT_ARCH=x86_64; else WANT_ARCH=arm64; fi

DEST="$WORK/dest-arch"
if OUT=$(run_installer "$DEST" "$WANT_ARCH" 2>&1); then fail "wrong-arch run unexpectedly succeeded: $OUT"; fi
printf '%s' "$OUT" | grep -q "No beta build for a $WANT_ARCH Mac" || fail "wrong-arch run gave the wrong message: $OUT"
[ ! -e "$DEST/Delupad.app" ] || fail "wrong-arch run installed something"
write_sums both
pass "refuses when SHA256SUMS has no build for this Mac's chip"

# --- the copy being replaced is already running -------------------------------
# A tiny compiled process at the destination app's own executable path: a
# copied /bin/sleep dies at once on macOS, and a shell script's process name
# is the shell. The installer matches this exact path, so a delu-pad process
# from somewhere else on the machine (a dev build) does not block the test.
DEST="$WORK/dest-running"
mkdir -p "$DEST/Delupad.app/Contents/MacOS"
printf '#include <unistd.h>\nint main(void) { sleep(30); return 0; }\n' >"$WORK/fake.c"
command -v cc >/dev/null 2>&1 || fail "cc is needed to build the fake running Delupad process"
cc -o "$DEST/Delupad.app/Contents/MacOS/delu-pad" "$WORK/fake.c" || fail "could not build the fake running Delupad process"
printf 'running copy\n' >"$DEST/Delupad.app/Contents/MacOS/OLD-MARKER"
"$DEST/Delupad.app/Contents/MacOS/delu-pad" &
FAKE_PID=$!
sleep 0.3
pgrep -f "$DEST/Delupad.app/Contents/MacOS/delu-pad" >/dev/null 2>&1 || fail "fake running Delupad is not visible to pgrep"
if OUT=$(run_installer "$DEST" "$HOST_ARCH" 2>&1); then fail "running-app run unexpectedly succeeded: $OUT"; fi
printf '%s' "$OUT" | grep -q "Delupad is running" || fail "running-app run gave the wrong message: $OUT"
[ -f "$DEST/Delupad.app/Contents/MacOS/OLD-MARKER" ] || fail "running-app run touched the running copy"
kill "$FAKE_PID" 2>/dev/null || true
wait "$FAKE_PID" 2>/dev/null || true
FAKE_PID=""
pass "refuses to overwrite while the destination copy is running"

# --- truncated download does nothing -----------------------------------------
DEST="$WORK/dest-truncated"
mkdir -p "$DEST"
sed -e '$d' platforms/beta-host/install.sh >"$WORK/install-no-call.sh"
if ! OUT=$(env DELU_BETA_URL="$BASE" DELU_BETA_DEST="$DEST" sh <"$WORK/install-no-call.sh" 2>&1); then
  fail "truncated installer (no main call) failed loudly instead of doing nothing: $OUT"
fi
[ ! -e "$DEST/Delupad.app" ] || fail "truncated installer (no main call) installed something"
printf '%s' "$OUT" | grep -q "Downloading" && fail "truncated installer (no main call) started downloading: $OUT" || true
head -c 2000 platforms/beta-host/install.sh >"$WORK/install-cut.sh"
OUT=$(env DELU_BETA_URL="$BASE" DELU_BETA_DEST="$DEST" sh <"$WORK/install-cut.sh" 2>&1) || true
[ ! -e "$DEST/Delupad.app" ] || fail "mid-truncated installer installed something: $OUT"
pass "a truncated installer download runs nothing and installs nothing"

# --- beta-mac.sh keeps a numbered prerelease --------------------------------
# Stub repo: version.sh prints the version under test, release.sh records the
# DELU_PRERELEASE beta-mac.sh hands it. A phase-2 build from the 0.2.0-beta.1
# tag must not be renumbered to a bare 0.2.0-beta stamp.
STUB="$WORK/stub-repo"
mkdir -p "$STUB/scripts"
cp scripts/beta-mac.sh "$STUB/scripts/beta-mac.sh"
mkdir -p "$STUB/scripts/lib"
cp scripts/lib/channel.sh "$STUB/scripts/lib/channel.sh"
# shellcheck disable=SC2016
printf '#!/bin/sh\nif [ "${1:-}" = print ]; then printf "%%s\\n" "${STUB_VERSION:-0.1.0}"; fi\n' >"$STUB/scripts/version.sh"
# shellcheck disable=SC2016
printf '#!/bin/sh\nprintf "DELU_PRERELEASE=%%s\\n" "${DELU_PRERELEASE-<unset>}"\n' >"$STUB/scripts/release.sh"
chmod +x "$STUB/scripts/version.sh" "$STUB/scripts/release.sh"
stub_case() {
  # $1 = stub version, $2 = DELU_PRERELEASE to set ("<unset>" for none), $3 = expected
  local got
  if [ "$2" = "<unset>" ]; then
    got=$(env -u DELU_PRERELEASE STUB_VERSION="$1" bash "$STUB/scripts/beta-mac.sh")
  else
    got=$(DELU_PRERELEASE="$2" STUB_VERSION="$1" bash "$STUB/scripts/beta-mac.sh")
  fi
  [ "$got" = "DELU_PRERELEASE=$3" ] || fail "beta-mac version=$1 DELU_PRERELEASE=$2: got '$got', want DELU_PRERELEASE=$3"
}
stub_case 0.2.0-beta.1 "<unset>" "<unset>"
stub_case 0.2.0-beta.1 beta.1 beta.1
stub_case 0.1.0 "<unset>" beta
stub_case 0.1.0 beta.1 beta.1
pass "beta-mac keeps a numbered prerelease and still marks plain versions as beta"

# --- upload script gates: numbered beta version + key scan -------------------
UP="$WORK/upload-cases"
mkdir -p "$UP"
make_sidecar() { (cd "$(dirname "$1")" && shasum -a 256 "$(basename "$1")" >"$(basename "$1").sha256"); }
make_sidecar "$SRV/$NAME_HOST"
OUT=$(scripts/beta-upload.sh "$SRV/$NAME_HOST" 2>&1) || fail "clean numbered-beta upload dry run failed: $OUT"
printf '%s' "$OUT" | grep -q "layout check passed" || fail "clean upload dry run did not report the layout check: $OUT"
printf '%s' "$OUT" | grep -q "key scan passed" || fail "clean upload dry run did not report the key scan: $OUT"
printf '%s' "$OUT" | grep -q "cf r2 objects put" || fail "upload plan does not show the cf commands: $OUT"
printf '%s' "$OUT" | grep -q "caching is set by the beta downloads Worker" || fail "upload plan does not print the Worker caching step: $OUT"
pass "upload dry run accepts a clean numbered beta image after the key scan"

cp "$SRV/$NAME_HOST" "$UP/delu-pad-0.2.0+20261213T0000Z-macos-$HOST_ARCH-unsigned.dmg"
make_sidecar "$UP/delu-pad-0.2.0+20261213T0000Z-macos-$HOST_ARCH-unsigned.dmg"
if OUT=$(scripts/beta-upload.sh "$UP/delu-pad-0.2.0+20261213T0000Z-macos-$HOST_ARCH-unsigned.dmg" 2>&1); then fail "plain-version upload unexpectedly accepted: $OUT"; fi
printf '%s' "$OUT" | grep -q "not a numbered beta" || fail "plain-version refusal gave the wrong message: $OUT"

cp "$SRV/$NAME_HOST" "$UP/delu-pad-0.2.0-beta+20261213T0000Z-macos-$HOST_ARCH-unsigned.dmg"
make_sidecar "$UP/delu-pad-0.2.0-beta+20261213T0000Z-macos-$HOST_ARCH-unsigned.dmg"
if OUT=$(scripts/beta-upload.sh "$UP/delu-pad-0.2.0-beta+20261213T0000Z-macos-$HOST_ARCH-unsigned.dmg" 2>&1); then fail "unnumbered-beta upload unexpectedly accepted: $OUT"; fi
printf '%s' "$OUT" | grep -q "not a numbered beta" || fail "unnumbered-beta refusal gave the wrong message: $OUT"
pass "upload refuses plain and unnumbered-beta versions"

planted_dmg() {
  # $1 = token appended to the app binary, $2 = dmg path
  local stage2="$WORK/stage-planted"
  rm -rf "$stage2"
  mkdir -p "$stage2"
  ditto "$APP" "$stage2/Delupad.app"
  printf '"%s"' "$1" >>"$stage2/Delupad.app/Contents/MacOS/delu-pad"
  platforms/macos/make-dmg.sh "$stage2/Delupad.app" "$2" >/dev/null 2>&1 || return 1
  make_sidecar "$2"
}
planted_dmg 'oc_sk_testtoken12345678901234' "$UP/delu-pad-0.2.0-beta.1+20261213T0000Z-macos-$HOST_ARCH-unsigned.dmg" || fail "could not build planted oc_sk_ image"
if OUT=$(scripts/beta-upload.sh "$UP/delu-pad-0.2.0-beta.1+20261213T0000Z-macos-$HOST_ARCH-unsigned.dmg" 2>&1); then fail "oc_sk_-planted upload unexpectedly accepted: $OUT"; fi
printf '%s' "$OUT" | grep -q "oc_sk_" || fail "oc_sk_ refusal gave the wrong message: $OUT"

planted_dmg 'sk-fakeAAAAAAAAAAAAAAAAAAAAAAAAAAAA' "$UP/delu-pad-0.2.0-beta.1+20261213T0000Z-macos-$HOST_ARCH-unsigned.dmg" || fail "could not rebuild planted sk- image"
if OUT=$(scripts/beta-upload.sh "$UP/delu-pad-0.2.0-beta.1+20261213T0000Z-macos-$HOST_ARCH-unsigned.dmg" 2>&1); then fail "sk--planted upload unexpectedly accepted: $OUT"; fi
printf '%s' "$OUT" | grep -q "sk- pattern" || fail "sk- refusal gave the wrong message: $OUT"

planted_dmg 'Paste your oc_sk_ key' "$UP/delu-pad-0.2.0-beta.1+20261213T0000Z-macos-$HOST_ARCH-unsigned.dmg" || fail "could not build oc_sk_-prefix image"
OUT=$(scripts/beta-upload.sh "$UP/delu-pad-0.2.0-beta.1+20261213T0000Z-macos-$HOST_ARCH-unsigned.dmg" 2>&1) || fail "oc_sk_ prefix-only (settings copy) upload dry run failed: $OUT"
printf '%s' "$OUT" | grep -q "key scan passed" || fail "oc_sk_ prefix-only image did not pass the scan: $OUT"
pass "upload key scan accepts the bare oc_sk_ prefix in settings copy"
printf '%s' "$OUT" | grep -q "$BETA_BASE_URL" || fail "the upload plan does not name $BETA_BASE_URL: $OUT"
printf '%s' "$OUT" | grep -q "$BETA_PATH_PREFIX/releases/<version>/<dmg>" || fail "the upload plan's cache note lacks $BETA_PATH_PREFIX/releases: $OUT"
OUT=$(scripts/beta-ratelimit.sh 2>&1) || fail "rate-limit dry run failed: $OUT"
printf '%s' "$OUT" | grep -qF "wildcard \"$BETA_PATH_PREFIX/*\"" || fail "the rate-limit expression lacks $BETA_PATH_PREFIX/*: $OUT"
printf '%s' "$OUT" | grep -qF 'wildcard "/releases/*"' || fail "the rate-limit expression lost the old /releases/* address: $OUT"
pass "upload plan and rate-limit expression use the download prefix"
pass "upload key scan refuses planted oc_sk_ and credential-shaped sk- tokens"

echo "test-beta-host: all cases passed"
