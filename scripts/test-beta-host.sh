#!/usr/bin/env bash
# Local tests for platforms/beta-host/install.sh against a throwaway
# file server on 127.0.0.1 that has GitHub's release layout (latest/download/<file> and
# download/<tag>/<file>). Builds a tiny fake
# Delupad.app disk image, serves it with a generated SHA256SUMS, and
# runs the real installer against it: happy path, a named tag, bad hash, wrong arch,
# and Delupad already running. The Linux path runs here too (DELU_BETA_OS=Linux
# with a throwaway HOME, fixture tarballs); the real thing in Linux containers
# is scripts/test-beta-linux.sh. Nothing leaves this machine (no GitHub, no gh, no cf), and the
# server and fake processes started here are stopped again.
set -euo pipefail
export PATH="$HOME/.cargo/bin:$PATH"
cd "$(dirname "${BASH_SOURCE[0]}")/.."

fail() { echo "test-beta-host: FAIL: $*" >&2; exit 1; }
pass() { echo "test-beta-host: ok: $*"; }

# The two addresses of a beta each have one written home (scripts/lib/beta-host.sh): the install host in
# platforms/beta-host/INSTALL_HOST, and where the release files are in install.sh's RELEASES_URL line.
. scripts/lib/beta-host.sh
beta_host_load
[ "$BETA_RELEASES_URL" = "https://github.com/zyizmoi/delupad/releases" ] || fail "install.sh's default releases address is $BETA_RELEASES_URL, not the GitHub Releases of zyizmoi/delupad"
[ "$BETA_INSTALL_CMD" = "curl -fsSL https://$BETA_HOST/install.sh | sh" ] || fail "the tester command is '$BETA_INSTALL_CMD'"
printf '%s' "$BETA_HOST" | grep -q '^[A-Za-z0-9.-]*$' || fail "INSTALL_HOST is not one bare host name"
[ "$(wc -l <platforms/beta-host/INSTALL_HOST | tr -d ' ')" = 0 ] || fail "platforms/beta-host/INSTALL_HOST must hold the host without a newline (the app builds its install command from it)"
pass "install.sh names the GitHub Releases of zyizmoi/delupad; the install host has one home"

# The tester guide shows the install command once, exactly as the scripts build it.
[ "$(grep -c -F "$BETA_INSTALL_CMD" docs/beta/tester-guide.md)" = 1 ] || fail "docs/beta/tester-guide.md must show '$BETA_INSTALL_CMD' exactly once"
pass "the tester guide shows the install command once"

# The install host is named once, in INSTALL_HOST, and it appears in these other places only. A new
# file that names it fails here, so the list stays true. The name also reads as the Linux install folder
# (~/.local/delupad.app, .delupad.app.new): a name after a path or a dot is not the host, and
# install_source.rs, which names that folder in its doc comments, is listed for it.
HOST_RE="(://|(^|[^/.A-Za-z0-9-]))$(printf '%s' "$BETA_HOST" | sed 's/\./\\./g')"
HOST_PLACES=$( (git grep -l -E "$HOST_RE" || true) | sort | tr '\n' ' ')
HOST_ALLOWED="apps/delu-pad/src/install_source.rs cicd/network-allowlist.txt docs/architecture/network.md docs/beta/tester-guide.md docs/spec/specs/release-feed.md platforms/beta-host/INSTALL_HOST platforms/beta-host/README.md platforms/beta-host/worker/cloudflare.config.ts platforms/beta-host/worker/src/host.ts platforms/beta-host/worker/test/index.test.ts scripts/lib/beta-host.sh scripts/release-feed.local.example.sh site/README.md site/src/config.ts site/worker/clicks.test.ts site/worker/cloudflare.config.ts "
for place in $HOST_PLACES; do
  case " $HOST_ALLOWED " in
    *" $place "*) ;;
    *) fail "$place names the install host $BETA_HOST; the places are listed in HOST_ALLOWED of this script, and a new one needs a reason" ;;
  esac
done
pass "the install host appears only where it is listed"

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
# The server mirrors GitHub: a tag's files are flat under download/<tag>/, and latest/download is the newest tag's folder.
REL="$WORK/server"
SRV="$REL/download/v$VERSION"
PUB="$SRV"
mkdir -p "$SRV" "$REL/latest"
ln -s "../download/v$VERSION" "$REL/latest/download"
NAME_HOST="delu-pad-$VERSION+20261213T0000Z-macos-$HOST_ARCH-unsigned.dmg"
NAME_OTHER="delu-pad-$VERSION+20261213T0000Z-macos-$OTHER_ARCH-unsigned.dmg"
# Laid out through the real packaging path (make-dmg.sh writes the .DS_Store
# window): beta-upload.sh refuses a disk image without the layout, dry-run too.
platforms/macos/make-dmg.sh "$APP" "$SRV/$NAME_HOST" >/dev/null 2>&1 || fail "could not create the fixture disk image"
cp "$SRV/$NAME_HOST" "$SRV/$NAME_OTHER"

# Linux fixture tarballs: the layout platforms/linux/package-linux.sh packs (bin/, share/applications,
# share/icons/hicolor/<size>/apps), with copies of /bin/sleep as the programs.
LX_STAMP="$VERSION+20261213T0000Z"
make_linux_tar() {
  # $1 = arch, $2 = output .tar.gz, $3 = optional token appended to bin/delu-pad
  local arch=$1 out=$2 token=${3:-} name="delu-pad-$LX_STAMP-$1" stage="$WORK/lxstage"
  rm -rf "$stage"
  mkdir -p "$stage/$name/bin" "$stage/$name/share/applications" "$stage/$name/share/icons/hicolor/48x48/apps" "$stage/$name/share/icons/hicolor/512x512/apps"
  cp /bin/sleep "$stage/$name/bin/delu-pad"
  cp /bin/sleep "$stage/$name/bin/delu"
  printf '"fixture for %s"' "$arch" >>"$stage/$name/bin/delu-pad"
  [ -z "$token" ] || printf '"%s"' "$token" >>"$stage/$name/bin/delu-pad"
  printf 'png-48\n' >"$stage/$name/share/icons/hicolor/48x48/apps/app.delu.pad.png"
  printf 'png-512\n' >"$stage/$name/share/icons/hicolor/512x512/apps/app.delu.pad.png"
  printf '[Desktop Entry]\nType=Application\nName=Delupad\nExec=delu-pad %%U\nIcon=app.delu.pad\nTerminal=false\n' >"$stage/$name/share/applications/app.delu.pad.desktop"
  tar -C "$stage" -czf "$out" "$name"
  (cd "$(dirname "$out")" && shasum -a 256 "$(basename "$out")" >"$(basename "$out").sha256")
}
LX_X86="delu-pad-$LX_STAMP-x86_64.tar.gz"
LX_ARM="delu-pad-$LX_STAMP-aarch64.tar.gz"
make_linux_tar x86_64 "$SRV/$LX_X86"
make_linux_tar aarch64 "$SRV/$LX_ARM"

write_sums() {
  # $1 = extra line to include ("host", "other" or "both"); writes SHA256SUMS
  local sums="$PUB/SHA256SUMS" sum_host sum_other
  sum_host=$(shasum -a 256 "$SRV/$NAME_HOST" | awk '{print $1}')
  sum_other=$(shasum -a 256 "$SRV/$NAME_OTHER" | awk '{print $1}')
  : >"$sums"
  # The Linux tarballs are always listed (the Mac cases look only at the macos- lines).
  printf '%s  %s\n' "$(shasum -a 256 "$SRV/$LX_ARM" | awk '{print $1}')" "$LX_ARM" >>"$sums"
  printf '%s  %s\n' "$(shasum -a 256 "$SRV/$LX_X86" | awk '{print $1}')" "$LX_X86" >>"$sums"
  case $1 in
    host | both) printf '%s  %s\n' "$sum_host" "$NAME_HOST" >>"$sums" ;;
  esac
  case $1 in
    other | both) printf '%s  %s\n' "$sum_other" "$NAME_OTHER" >>"$sums" ;;
  esac
}
write_sums both

# --- local file server -------------------------------------------------------
PORT=$(AUTO_PORT=1 scripts/port-check.sh 8947 beta-host-test 2>/dev/null) || fail "no free port for the test server"
python3 -m http.server "$PORT" --bind 127.0.0.1 --directory "$WORK/server" >"$WORK/server.log" 2>&1 &
SERVER_PID=$!
BASE="http://127.0.0.1:$PORT"
for _ in $(seq 1 50); do
  curl -fsS "$BASE/latest/download/SHA256SUMS" >/dev/null 2>&1 && break
  sleep 0.1
done
curl -fsS "$BASE/latest/download/SHA256SUMS" >/dev/null 2>&1 || fail "test server did not come up on $BASE"

run_installer() {
  # $1 = dest dir, $2 = arch; output on stdout+stderr, exit code preserved
  env -u DELU_BETA_TAG DELU_BETA_URL="$BASE" DELU_BETA_DEST="$1" DELU_BETA_ARCH="$2" sh platforms/beta-host/install.sh
}

# --- happy path --------------------------------------------------------------
DEST="$WORK/dest-happy"
OUT=$(run_installer "$DEST" "$HOST_ARCH" 2>&1) || fail "happy path failed: $OUT"
[ -x "$DEST/Delupad.app/Contents/MacOS/delu-pad" ] || fail "happy path did not install Delupad.app into $DEST"
printf '%s' "$OUT" | grep -q "Delupad is installed" || fail "happy path output did not say Delupad is installed: $OUT"
printf '%s' "$OUT" | grep -q "macos-$HOST_ARCH-" || fail "happy path picked the wrong arch: $OUT"
pass "installs the $HOST_ARCH build into a fresh folder and says so"

# --- a named tag: the tag's files, not the latest release's ------------------
# latest/download now points at a newer release whose build is not there; a run with no tag follows it
# and fails, a run with the tag (with or without the v) installs the files of download/v$VERSION.
NEWER="$REL/download/v0.2.0-beta.2"
mkdir -p "$NEWER"
printf '%s  delu-pad-0.2.0-beta.2+20261214T0000Z-macos-%s-unsigned.dmg\n' "$(printf x | shasum -a 256 | awk '{print $1}')" "$HOST_ARCH" >"$NEWER/SHA256SUMS"
rm "$REL/latest/download"
ln -s "../download/v0.2.0-beta.2" "$REL/latest/download"
DEST="$WORK/dest-latest"
if OUT=$(run_installer "$DEST" "$HOST_ARCH" 2>&1); then fail "a run that follows latest to a release with no file unexpectedly succeeded: $OUT"; fi
printf '%s' "$OUT" | grep -q "0.2.0-beta.2" || fail "a run with no tag did not follow latest/download: $OUT"
[ ! -e "$DEST/Delupad.app" ] || fail "a failed latest run installed something"
for tag in "v$VERSION" "$VERSION"; do
  DEST="$WORK/dest-tag-$tag"
  OUT=$(env DELU_BETA_TAG="$tag" DELU_BETA_URL="$BASE" DELU_BETA_DEST="$DEST" DELU_BETA_ARCH="$HOST_ARCH" sh platforms/beta-host/install.sh 2>&1) || fail "install of tag $tag failed: $OUT"
  [ -x "$DEST/Delupad.app/Contents/MacOS/delu-pad" ] || fail "tag $tag did not install Delupad.app"
  printf '%s' "$OUT" | grep -q "$VERSION+" || fail "tag $tag installed another release: $OUT"
done
if OUT=$(env DELU_BETA_TAG="v9.9.9" DELU_BETA_URL="$BASE" DELU_BETA_DEST="$WORK/dest-notag" DELU_BETA_ARCH="$HOST_ARCH" sh platforms/beta-host/install.sh 2>&1); then fail "an unknown tag unexpectedly succeeded: $OUT"; fi
printf '%s' "$OUT" | grep -q "Could not download" || fail "an unknown tag gave the wrong message: $OUT"
if OUT=$(env DELU_BETA_TAG="v1/../x" DELU_BETA_URL="$BASE" DELU_BETA_DEST="$WORK/dest-badtag" DELU_BETA_ARCH="$HOST_ARCH" sh platforms/beta-host/install.sh 2>&1); then fail "a tag with a slash unexpectedly succeeded: $OUT"; fi
printf '%s' "$OUT" | grep -q "character a release name cannot have" || fail "a bad tag gave the wrong message: $OUT"
rm "$REL/latest/download"
ln -s "../download/v$VERSION" "$REL/latest/download"
rm -rf "$NEWER"
pass "DELU_BETA_TAG installs that release (with or without the v), latest follows latest/download, and a bad or unknown tag installs nothing"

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

# --- Linux: the same installer, a throwaway HOME ------------------------------
# DELU_BETA_OS=Linux runs the Linux path on this Mac against the fixture tarballs; ldd is not
# here, so the missing-library check is covered by the container run (hosting.md).
run_linux() {
  # $1 = HOME, $2 = arch, then extra VAR=value settings
  local home=$1 arch=$2
  shift 2
  env -u XDG_DATA_HOME -u DELU_BETA_DEST -u DELU_BETA_TAG HOME="$home" DELU_BETA_OS=Linux DELU_BETA_URL="$BASE" DELU_BETA_ARCH="$arch" "$@" sh platforms/beta-host/install.sh
}
no_leftovers() {
  # $1 = folder; fails when staging or backup folders or temp files are left behind
  local leftover
  for leftover in "$1"/.delupad.app.* "$1"/share/applications/.app.* "$1"/share/icons/hicolor/*/apps/.app.*; do
    [ -e "$leftover" ] && fail "a Linux run left staging, backup or temp files behind: $leftover"
  done
  return 0
}

LHOME="$WORK/lhome-happy"
mkdir -p "$LHOME"
OUT=$(run_linux "$LHOME" x86_64 2>&1) || fail "Linux happy path failed: $OUT"
APPDIR="$LHOME/.local/delupad.app"
[ -x "$APPDIR/bin/delu-pad" ] && [ -x "$APPDIR/bin/delu" ] || fail "Linux happy path did not install the programs into $APPDIR: $OUT"
[ "$(readlink "$LHOME/.local/bin/delu-pad")" = "$APPDIR/bin/delu-pad" ] || fail "Linux happy path did not link delu-pad in ~/.local/bin"
[ "$(readlink "$LHOME/.local/bin/delu")" = "$APPDIR/bin/delu" ] || fail "Linux happy path did not link delu in ~/.local/bin"
grep -qx "Exec=$APPDIR/bin/delu-pad %U" "$LHOME/.local/share/applications/app.delu.pad.desktop" || fail "the menu entry's Exec is not the installed path: $(cat "$LHOME/.local/share/applications/app.delu.pad.desktop")"
grep -qx 'Icon=app.delu.pad' "$LHOME/.local/share/applications/app.delu.pad.desktop" || fail "the menu entry lost its Icon line"
[ -f "$LHOME/.local/share/icons/hicolor/48x48/apps/app.delu.pad.png" ] && [ -f "$LHOME/.local/share/icons/hicolor/512x512/apps/app.delu.pad.png" ] || fail "Linux happy path did not install the icons"
printf '%s' "$OUT" | grep -q "Delupad is installed in $APPDIR" || fail "Linux happy path did not say where Delupad is installed: $OUT"
printf '%s' "$OUT" | grep -q "x86_64.tar.gz" || fail "Linux happy path picked the wrong file: $OUT"
printf '%s' "$OUT" | grep -q "Check passed" || fail "Linux happy path did not report the checksum check: $OUT"
no_leftovers "$LHOME/.local"
pass "Linux: installs the x86_64 tarball per user (app, links, menu entry with the full path, icons)"

LHOME="$WORK/lhome-arm"
mkdir -p "$LHOME"
OUT=$(run_linux "$LHOME" arm64 2>&1) || fail "Linux arm64 spelling run failed: $OUT"
printf '%s' "$OUT" | grep -q "aarch64.tar.gz" || fail "Linux arm64 spelling did not pick the aarch64 tarball: $OUT"
pass "Linux: arm64 and aarch64 both pick the aarch64 tarball"

# XDG_DATA_HOME moves the menu entry and the icons, not the app; a path with a space is quoted in Exec.
LHOME="$WORK/lhome xdg"
mkdir -p "$LHOME"
OUT=$(run_linux "$LHOME" x86_64 XDG_DATA_HOME="$WORK/xdg data" 2>&1) || fail "Linux XDG run failed: $OUT"
grep -qx "Exec=\"$LHOME/.local/delupad.app/bin/delu-pad\" %U" "$WORK/xdg data/applications/app.delu.pad.desktop" || fail "the menu entry's Exec is not quoted for a path with a space: $(cat "$WORK/xdg data/applications/app.delu.pad.desktop")"
[ -f "$WORK/xdg data/icons/hicolor/48x48/apps/app.delu.pad.png" ] || fail "the icons did not follow XDG_DATA_HOME"
[ ! -e "$LHOME/.local/share" ] || fail "XDG_DATA_HOME was set but something went to ~/.local/share"
pass "Linux: honours XDG_DATA_HOME and quotes a path with a space in the menu entry"

# Upgrade over an existing install; DELU_BETA_DEST moves the app and links.
LHOME="$WORK/lhome-upgrade"
mkdir -p "$LHOME/.local/delupad.app/bin" "$LHOME/.local/bin" "$LHOME/.local/share/applications"
printf 'old copy\n' >"$LHOME/.local/delupad.app/OLD-MARKER"
ln -s "$LHOME/.local/delupad.app/bin/delu-pad" "$LHOME/.local/bin/delu-pad"
printf '[Desktop Entry]\nExec=/old/path\n' >"$LHOME/.local/share/applications/app.delu.pad.desktop"
OUT=$(run_linux "$LHOME" x86_64 2>&1) || fail "Linux upgrade run failed: $OUT"
[ ! -e "$LHOME/.local/delupad.app/OLD-MARKER" ] || fail "Linux upgrade left the old copy's files behind"
[ -x "$LHOME/.local/delupad.app/bin/delu-pad" ] || fail "Linux upgrade did not install the new programs"
grep -q "/old/path" "$LHOME/.local/share/applications/app.delu.pad.desktop" && fail "Linux upgrade left the old menu entry"
no_leftovers "$LHOME/.local"
LHOME="$WORK/lhome-dest"
mkdir -p "$LHOME"
OUT=$(run_linux "$LHOME" x86_64 DELU_BETA_DEST="$WORK/lx-dest" 2>&1) || fail "Linux DELU_BETA_DEST run failed: $OUT"
[ -x "$WORK/lx-dest/delupad.app/bin/delu-pad" ] && [ -L "$WORK/lx-dest/bin/delu-pad" ] || fail "DELU_BETA_DEST did not move the app and links"
pass "Linux: upgrades over an existing install, leaves nothing behind, and DELU_BETA_DEST moves it"

# Bad hash: nothing is installed, an existing copy stays.
cp "$PUB/SHA256SUMS" "$WORK/SHA256SUMS.good"
sed -i '' 's/^[0-9a-f]\{64\}/0000000000000000000000000000000000000000000000000000000000000000/' "$PUB/SHA256SUMS"
LHOME="$WORK/lhome-badhash"
mkdir -p "$LHOME"
if OUT=$(run_linux "$LHOME" x86_64 2>&1); then fail "Linux bad-hash run unexpectedly succeeded: $OUT"; fi
printf '%s' "$OUT" | grep -q "does not match SHA256SUMS" || fail "Linux bad-hash run gave the wrong message: $OUT"
printf '%s' "$OUT" | grep -q "Nothing was installed" || fail "Linux bad-hash run did not say nothing was installed: $OUT"
[ -z "$(ls -A "$LHOME")" ] || fail "Linux bad-hash run created files in HOME: $(ls -A "$LHOME")"
LHOME="$WORK/lhome-badhash-old"
mkdir -p "$LHOME/.local/delupad.app"
printf 'old copy\n' >"$LHOME/.local/delupad.app/OLD-MARKER"
if OUT=$(run_linux "$LHOME" x86_64 2>&1); then fail "Linux bad-hash upgrade unexpectedly succeeded: $OUT"; fi
[ -f "$LHOME/.local/delupad.app/OLD-MARKER" ] && [ ! -e "$LHOME/.local/bin" ] || fail "Linux bad-hash run touched the existing install"
cp "$WORK/SHA256SUMS.good" "$PUB/SHA256SUMS"
pass "Linux: a hash mismatch installs nothing and leaves an old install alone"

# A tarball that is not the layout we expect installs nothing.
LHOME="$WORK/lhome-badtar"
mkdir -p "$LHOME" "$WORK/badtar/x"
printf 'not a program\n' >"$WORK/badtar/x/README"
cp "$SRV/$LX_X86" "$WORK/lx-x86.good"
tar -C "$WORK/badtar" -czf "$SRV/$LX_X86" x
printf '%s  %s\n' "$(shasum -a 256 "$SRV/$LX_X86" | awk '{print $1}')" "$LX_X86" >"$PUB/SHA256SUMS"
if OUT=$(run_linux "$LHOME" x86_64 2>&1); then fail "Linux bad-layout run unexpectedly succeeded: $OUT"; fi
printf '%s' "$OUT" | grep -q "is missing bin/delu-pad" || fail "Linux bad-layout run gave the wrong message: $OUT"
[ -z "$(ls -A "$LHOME")" ] || fail "Linux bad-layout run created files in HOME"
cp "$WORK/lx-x86.good" "$SRV/$LX_X86"
cp "$WORK/SHA256SUMS.good" "$PUB/SHA256SUMS"
pass "Linux: a tarball without the expected programs installs nothing"

# A foreign file where a link should go: refuse before changing anything.
LHOME="$WORK/lhome-foreign"
mkdir -p "$LHOME/.local/bin"
printf '#!/bin/sh\n' >"$LHOME/.local/bin/delu"
if OUT=$(run_linux "$LHOME" x86_64 2>&1); then fail "Linux foreign-file run unexpectedly succeeded: $OUT"; fi
printf '%s' "$OUT" | grep -q "not a link made by this installer" || fail "Linux foreign-file run gave the wrong message: $OUT"
[ ! -e "$LHOME/.local/delupad.app" ] || fail "Linux foreign-file run installed something"
pass "Linux: refuses to overwrite a file in ~/.local/bin that is not a link"

# No build for this arch, and an unsupported OS.
sed '/-aarch64\.tar\.gz/d' "$PUB/SHA256SUMS" >"$WORK/SHA256SUMS.noarm" && cp "$WORK/SHA256SUMS.noarm" "$PUB/SHA256SUMS"
LHOME="$WORK/lhome-noarch"
mkdir -p "$LHOME"
if OUT=$(run_linux "$LHOME" aarch64 2>&1); then fail "Linux wrong-arch run unexpectedly succeeded: $OUT"; fi
printf '%s' "$OUT" | grep -q "No beta build for a aarch64 Linux computer" || fail "Linux wrong-arch run gave the wrong message: $OUT"
cp "$WORK/SHA256SUMS.good" "$PUB/SHA256SUMS"
if OUT=$(run_linux "$LHOME" riscv64 2>&1); then fail "Linux unknown-chip run unexpectedly succeeded: $OUT"; fi
printf '%s' "$OUT" | grep -q "has no beta build" || fail "Linux unknown-chip run gave the wrong message: $OUT"
if OUT=$(run_linux "$LHOME" x86_64 DELU_BETA_OS=FreeBSD 2>&1); then fail "unsupported-OS run unexpectedly succeeded: $OUT"; fi
printf '%s' "$OUT" | grep -q "macOS and Linux only" || fail "unsupported-OS run gave the wrong message: $OUT"
pass "Linux: refuses an arch with no build, an unknown chip and an unsupported OS"

# The installed copy is running: found by its path, so another delu-pad does not block the install.
LHOME="$WORK/lhome-running"
mkdir -p "$LHOME/.local/delupad.app/bin"
cc -o "$LHOME/.local/delupad.app/bin/delu-pad" "$WORK/fake.c" || fail "could not build the fake running Delupad process"
printf 'running copy\n' >"$LHOME/.local/delupad.app/OLD-MARKER"
"$LHOME/.local/delupad.app/bin/delu-pad" &
FAKE_PID=$!
sleep 0.3
if OUT=$(run_linux "$LHOME" x86_64 2>&1); then fail "Linux running-app run unexpectedly succeeded: $OUT"; fi
printf '%s' "$OUT" | grep -q "Delupad is running" || fail "Linux running-app run gave the wrong message: $OUT"
[ -f "$LHOME/.local/delupad.app/OLD-MARKER" ] || fail "Linux running-app run touched the running copy"
kill "$FAKE_PID" 2>/dev/null || true
wait "$FAKE_PID" 2>/dev/null || true
FAKE_PID=""
pass "Linux: refuses to overwrite while the installed copy is running"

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
printf '%s' "$OUT" | grep -q "gh release create v$VERSION --repo $BETA_REPO --draft --verify-tag" || fail "upload plan does not show the draft release command: $OUT"
printf '%s' "$OUT" | grep -q "gh release edit v$VERSION --repo $BETA_REPO --draft=false --latest" || fail "upload plan does not show the publish command: $OUT"
printf '%s' "$OUT" | grep -q "cf r2" && fail "a plain upload plan puts something on the install host: $OUT"
printf '%s' "$OUT" | grep -q "dry run: nothing was published" || fail "upload dry run did not say nothing was published: $OUT"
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
printf '%s' "$OUT" | grep -q "$BETA_RELEASES_URL" || fail "the upload plan does not name $BETA_RELEASES_URL: $OUT"
printf '%s' "$OUT" | grep -qF "$BETA_INSTALL_CMD" || fail "the upload plan does not end with the install command: $OUT"
printf '%s' "$OUT" | grep -q -- "--proto" && fail "the upload plan still prints the long installer command: $OUT"
printf '%s' "$OUT" | grep -q "/downloads" && fail "the upload plan names /downloads: $OUT"
OUT=$(scripts/beta-ratelimit.sh 2>&1) || fail "rate-limit dry run failed: $OUT"
for rl_path in /releases/ /beta/ /downloads/; do
  printf '%s' "$OUT" | grep -qF "wildcard \"$rl_path*\"" || fail "the rate-limit expression lacks $rl_path*: $OUT"
done
pass "upload plan names the GitHub release; the rate-limit expression keeps the host's own paths"
pass "upload key scan refuses planted oc_sk_ and credential-shaped sk- tokens"

# --- upload: Linux packages beside the disk images ---------------------------
LXUP="$WORK/linux-upload"
mkdir -p "$LXUP"
cp "$SRV/$LX_X86" "$SRV/$LX_X86.sha256" "$SRV/$LX_ARM" "$SRV/$LX_ARM.sha256" "$LXUP/"
OUT=$(scripts/beta-upload.sh "$LXUP/$LX_X86" "$LXUP/$LX_ARM" 2>&1) || fail "Linux tarball upload dry run failed: $OUT"
printf '%s' "$OUT" | grep -q "key scan passed for $LX_X86" || fail "Linux upload dry run did not scan the x86_64 tarball: $OUT"
printf '%s' "$OUT" | grep -q "key scan passed for $LX_ARM" || fail "Linux upload dry run did not scan the aarch64 tarball: $OUT"
printf '%s' "$OUT" | grep -q "layout check" && fail "Linux upload dry run ran the disk image layout check: $OUT"
printf '%s' "$OUT" | grep -qF "    asset   $LXUP/$LX_X86" || fail "Linux upload plan does not attach the tarball: $OUT"
printf '%s' "$OUT" | awk -v n="$LX_ARM" '$2 == n && length($1) == 64 { found = 1 } END { exit !found }' || fail "Linux upload plan's SHA256SUMS lacks the flat aarch64 tarball line: $OUT"
# Together with a disk image: one SHA256SUMS lists them all.
OUT=$(scripts/beta-upload.sh "$SRV/$NAME_HOST" "$LXUP/$LX_X86" "$LXUP/$LX_ARM" 2>&1) || fail "mixed upload dry run failed: $OUT"
[ "$(printf '%s' "$OUT" | grep -cE "^    [0-9a-f]{64}  delu-pad-")" = 3 ] || fail "mixed upload plan does not list three files in SHA256SUMS: $OUT"
pass "upload dry run accepts Linux tarballs alone and beside a disk image, and lists them in SHA256SUMS"

cp "$LXUP/$LX_X86" "$LXUP/delu-pad-$LX_STAMP-riscv64.tar.gz"
if OUT=$(scripts/beta-upload.sh "$LXUP/delu-pad-$LX_STAMP-riscv64.tar.gz" 2>&1); then fail "wrong-arch Linux upload unexpectedly accepted: $OUT"; fi
printf '%s' "$OUT" | grep -q "is not a beta file" || fail "wrong-arch Linux refusal gave the wrong message: $OUT"
cp "$LXUP/$LX_X86" "$LXUP/delu-pad-0.2.0+20261213T0000Z-x86_64.tar.gz"
if OUT=$(scripts/beta-upload.sh "$LXUP/delu-pad-0.2.0+20261213T0000Z-x86_64.tar.gz" 2>&1); then fail "plain-version Linux upload unexpectedly accepted: $OUT"; fi
printf '%s' "$OUT" | grep -q "not a numbered beta" || fail "plain-version Linux refusal gave the wrong message: $OUT"
cp "$LXUP/$LX_X86" "$LXUP/delu-pad-0.2.0-beta.2+20261213T0000Z-x86_64.tar.gz"
if OUT=$(scripts/beta-upload.sh "$LXUP/$LX_X86" "$LXUP/delu-pad-0.2.0-beta.2+20261213T0000Z-x86_64.tar.gz" 2>&1); then fail "two-version upload unexpectedly accepted: $OUT"; fi
printf '%s' "$OUT" | grep -qE "two tar files for x86_64|disagree on version" || fail "two-version refusal gave the wrong message: $OUT"
if OUT=$(scripts/beta-upload.sh "$LXUP/$LX_X86" "$LXUP/$LX_X86" 2>&1); then fail "duplicate Linux upload unexpectedly accepted: $OUT"; fi
printf '%s' "$OUT" | grep -q "two tar files for x86_64" || fail "duplicate Linux refusal gave the wrong message: $OUT"
printf 'tampered' >>"$LXUP/$LX_ARM"
if OUT=$(scripts/beta-upload.sh "$LXUP/$LX_ARM" 2>&1); then fail "tampered Linux upload unexpectedly accepted: $OUT"; fi
printf '%s' "$OUT" | grep -q "does not match its .sha256 sidecar" || fail "tampered Linux refusal gave the wrong message: $OUT"
printf 'flatpak' >"$LXUP/delu-pad-$LX_STAMP-x86_64.flatpak"
if OUT=$(scripts/beta-upload.sh "$LXUP/delu-pad-$LX_STAMP-x86_64.flatpak" 2>&1); then fail "a Flatpak upload was accepted: $OUT"; fi
printf '%s' "$OUT" | grep -q "is not a beta file" || fail "Flatpak refusal gave the wrong message: $OUT"
pass "upload refuses an unknown arch, a plain version, mixed versions, a duplicate, a changed file and a Flatpak"

make_linux_tar x86_64 "$LXUP/$LX_X86" 'oc_sk_testtoken12345678901234'
if OUT=$(scripts/beta-upload.sh "$LXUP/$LX_X86" 2>&1); then fail "oc_sk_-planted tarball unexpectedly accepted: $OUT"; fi
printf '%s' "$OUT" | grep -q "oc_sk_" || fail "oc_sk_ tarball refusal gave the wrong message: $OUT"
make_linux_tar x86_64 "$LXUP/$LX_X86" 'sk-fakeAAAAAAAAAAAAAAAAAAAAAAAAAAAA'
if OUT=$(scripts/beta-upload.sh "$LXUP/$LX_X86" 2>&1); then fail "sk--planted tarball unexpectedly accepted: $OUT"; fi
printf '%s' "$OUT" | grep -q "sk- pattern" || fail "sk- tarball refusal gave the wrong message: $OUT"
pass "upload key scan refuses planted keys in a Linux tarball"

# AppImage: an ELF-shaped runtime followed by a squashfs payload (usr/bin/delu-pad and delu), as the
# real AppImage is laid out; the scan finds the payload past the section header table.
if command -v mksquashfs >/dev/null 2>&1 && command -v unsquashfs >/dev/null 2>&1; then
  make_appimage() {
    # $1 = output, $2 = optional token appended to usr/bin/delu-pad
    local out=$1 token=${2:-} root="$WORK/appimage-root"
    rm -rf "$root"
    mkdir -p "$root/usr/bin"
    cp /bin/sleep "$root/usr/bin/delu-pad"
    cp /bin/sleep "$root/usr/bin/delu"
    printf '"appimage fixture"' >>"$root/usr/bin/delu-pad"
    [ -z "$token" ] || printf '"%s"' "$token" >>"$root/usr/bin/delu-pad"
    rm -f "$WORK/payload.squashfs"
    mksquashfs "$root" "$WORK/payload.squashfs" -no-progress -noappend >/dev/null 2>&1 || return 1
    python3 -I - "$out" "$WORK/payload.squashfs" <<'PY' || return 1
import struct, sys
# 64-byte ELF64 header whose section header table is empty and starts at byte 64:
# the payload begins at e_shoff + e_shentsize * e_shnum = 64.
header = bytearray(64)
header[:5] = b"\x7fELF\x02"
struct.pack_into("<Q", header, 0x28, 64)
struct.pack_into("<HH", header, 0x3A, 64, 0)
with open(sys.argv[1], "wb") as out:
    out.write(header)
    out.write(open(sys.argv[2], "rb").read())
PY
    chmod +x "$out"
    (cd "$(dirname "$out")" && shasum -a 256 "$(basename "$out")" >"$(basename "$out").sha256")
  }
  AI="delu-pad-$LX_STAMP-aarch64.AppImage"
  make_appimage "$LXUP/$AI" || fail "could not build the fixture AppImage"
  OUT=$(scripts/beta-upload.sh "$LXUP/$AI" 2>&1) || fail "AppImage upload dry run failed: $OUT"
  printf '%s' "$OUT" | grep -q "key scan passed for $AI" || fail "AppImage upload dry run did not scan the AppImage: $OUT"
  make_appimage "$LXUP/$AI" 'oc_sk_testtoken12345678901234' || fail "could not build the planted AppImage"
  if OUT=$(scripts/beta-upload.sh "$LXUP/$AI" 2>&1); then fail "oc_sk_-planted AppImage unexpectedly accepted: $OUT"; fi
  printf '%s' "$OUT" | grep -q "oc_sk_" || fail "oc_sk_ AppImage refusal gave the wrong message: $OUT"
  printf 'not an appimage' >"$LXUP/$AI"
  (cd "$LXUP" && shasum -a 256 "$AI" >"$AI.sha256")
  if OUT=$(scripts/beta-upload.sh "$LXUP/$AI" 2>&1); then fail "a non-AppImage was accepted: $OUT"; fi
  printf '%s' "$OUT" | grep -q "could not read the payload" || fail "non-AppImage refusal gave the wrong message: $OUT"
  pass "upload scans the AppImage's payload: accepts a clean one, refuses a planted key and an unreadable file"
else
  echo "test-beta-host: skipped: AppImage upload cases need mksquashfs and unsquashfs (brew install squashfs)"
fi

# --- upload: the update feed (--feed-dir) and the install host (--host) -----------------
FEED="$WORK/feed-stage"
mkdir -p "$FEED/releases/$VERSION" "$FEED/notes"
printf '<rss><item><enclosure url="x" sparkle:edSignature="abc"/></item></rss>\n' >"$FEED/appcast.xml"
printf '{"payload":"e30=","signature":"abc"}\n' >"$FEED/beta.json"
printf '<html></html>\n' >"$FEED/notes/$VERSION.html"
FEED_ZIP="delu-pad-$VERSION+20261213T0000Z-macos-$HOST_ARCH-unsigned.zip"
printf 'zip fixture\n' >"$FEED/releases/$VERSION/$FEED_ZIP"
OUT=$(scripts/beta-upload.sh --host --feed-dir "$FEED" "$SRV/$NAME_HOST" 2>&1) || fail "feed upload dry run failed: $OUT"
printf '%s' "$OUT" | grep -qF "    asset   $FEED/releases/$VERSION/$FEED_ZIP" || fail "the feed archive is not a release asset in the plan: $OUT"
printf '%s' "$OUT" | grep -q "cf r2 objects put install.sh " || fail "--host does not put install.sh in the plan: $OUT"
printf '%s' "$OUT" | grep -q "cf r2 objects put appcast.xml " || fail "--host does not put the appcast in the plan: $OUT"
printf '%s' "$OUT" | grep -q "cf r2 objects put beta.json " || fail "--host does not put the manifest in the plan: $OUT"
printf '%s' "$OUT" | grep -qE "cf r2 objects put [^ ]*(\.dmg|\.zip|SHA256SUMS) " && fail "--host puts a release file on the install host: $OUT"
OUT=$(scripts/beta-upload.sh --feed-dir "$FEED" "$SRV/$NAME_HOST" 2>&1) || fail "feed upload dry run without --host failed: $OUT"
printf '%s' "$OUT" | grep -q "cf r2" && fail "a plan without --host puts something on the install host: $OUT"
printf 'zip fixture\n' >"$FEED/releases/$VERSION/delu-pad-$VERSION+20261213T0000Z-macos-$OTHER_ARCH-unsigned.zip"
if OUT=$(scripts/beta-upload.sh --feed-dir "$FEED" "$SRV/$NAME_HOST" 2>&1); then fail "a feed archive with no matching disk image unexpectedly accepted: $OUT"; fi
printf '%s' "$OUT" | grep -q "no $OTHER_ARCH disk image is being published" || fail "the feed arch refusal gave the wrong message: $OUT"
pass "upload plan: feed archives are release assets, install.sh and the feed pointers go to the install host only with --host"

echo "test-beta-host: all cases passed"
