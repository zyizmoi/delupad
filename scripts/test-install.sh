#!/usr/bin/env bash
# Local tests for scripts/install.sh against a throwaway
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

fail() { echo "test-install: FAIL: $*" >&2; exit 1; }
pass() { echo "test-install: ok: $*"; }

# The two addresses of a beta each have one written home (scripts/lib/beta-host.sh): the install host in
# scripts/INSTALL_HOST, and where the release files are in install.sh's RELEASES_URL line.
. scripts/lib/beta-host.sh
beta_host_load
[ "$BETA_RELEASES_URL" = "https://github.com/zyizmoi/delupad/releases" ] || fail "install.sh's default releases address is $BETA_RELEASES_URL, not the GitHub Releases of zyizmoi/delupad"
[ "$BETA_INSTALL_CMD" = "curl -fsSL https://$BETA_HOST/install.sh | sh" ] || fail "the tester command is '$BETA_INSTALL_CMD'"
printf '%s' "$BETA_HOST" | grep -q '^[A-Za-z0-9.-]*$' || fail "INSTALL_HOST is not one bare host name"
[ "$(wc -l <scripts/INSTALL_HOST | tr -d ' ')" = 0 ] || fail "scripts/INSTALL_HOST must hold the host without a newline (the app builds its install command from it)"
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
HOST_ALLOWED="README.md apps/delu-pad/src/install_source.rs .config/network-allowlist.txt docs/architecture/network.md docs/beta/tester-guide.md scripts/INSTALL_HOST scripts/lib/beta-host.sh scripts/release-feed.local.example.sh "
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
# window), as the shipped disk images are.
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
PORT=$(python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])') || fail "no free port for the test server"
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
  env -u DELU_BETA_TAG DELU_BETA_URL="$BASE" DELU_BETA_DEST="$1" DELU_BETA_ARCH="$2" sh scripts/install.sh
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
  OUT=$(env DELU_BETA_TAG="$tag" DELU_BETA_URL="$BASE" DELU_BETA_DEST="$DEST" DELU_BETA_ARCH="$HOST_ARCH" sh scripts/install.sh 2>&1) || fail "install of tag $tag failed: $OUT"
  [ -x "$DEST/Delupad.app/Contents/MacOS/delu-pad" ] || fail "tag $tag did not install Delupad.app"
  printf '%s' "$OUT" | grep -q "$VERSION+" || fail "tag $tag installed another release: $OUT"
done
if OUT=$(env DELU_BETA_TAG="v9.9.9" DELU_BETA_URL="$BASE" DELU_BETA_DEST="$WORK/dest-notag" DELU_BETA_ARCH="$HOST_ARCH" sh scripts/install.sh 2>&1); then fail "an unknown tag unexpectedly succeeded: $OUT"; fi
printf '%s' "$OUT" | grep -q "Could not download" || fail "an unknown tag gave the wrong message: $OUT"
if OUT=$(env DELU_BETA_TAG="v1/../x" DELU_BETA_URL="$BASE" DELU_BETA_DEST="$WORK/dest-badtag" DELU_BETA_ARCH="$HOST_ARCH" sh scripts/install.sh 2>&1); then fail "a tag with a slash unexpectedly succeeded: $OUT"; fi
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
  env -u XDG_DATA_HOME -u DELU_BETA_DEST -u DELU_BETA_TAG HOME="$home" DELU_BETA_OS=Linux DELU_BETA_URL="$BASE" DELU_BETA_ARCH="$arch" "$@" sh scripts/install.sh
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

# A missing keyring is one note after the install, never a stop. The bus is a fake dbus-send
# whose answers are the names it is given.
fake_bus() {
  # $1 = folder, $2 = names running, $3 = names that can be started, or "none" for no bus at all
  mkdir -p "$1"
  if [ "$2" = none ]; then
    printf '#!/bin/sh\nexit 1\n' >"$1/dbus-send"
  else
    printf '#!/bin/sh\ncase "$*" in\n*ListActivatableNames*) names="%s" ;;\n*) names="%s" ;;\nesac\nfor n in $names; do printf "      string \\"%%s\\"\\n" "$n"; done\n' "$3" "$2" >"$1/dbus-send"
  fi
  chmod +x "$1/dbus-send"
}
cp "$WORK/SHA256SUMS.good" "$PUB/SHA256SUMS"
keyring_case() {
  # $1 = case name, $2 = running names, $3 = startable names, $4 = how many note lines
  local home="$WORK/lhome-keyring-$1" notes
  mkdir -p "$home"
  fake_bus "$WORK/bus-$1" "$2" "$3"
  OUT=$(run_linux "$home" x86_64 PATH="$WORK/bus-$1:$PATH" 2>&1) || fail "Linux keyring case $1 did not install: $OUT"
  [ -x "$home/.local/delupad.app/bin/delu-pad" ] || fail "Linux keyring case $1 did not install the programs"
  notes=$(printf '%s\n' "$OUT" | grep -c "^Note: no keyring found" || true)
  [ "$notes" = "$4" ] || fail "Linux keyring case $1 said $notes keyring lines, want $4: $OUT"
}
keyring_case none-found "org.freedesktop.DBus" "org.freedesktop.systemd1" 1
keyring_case running "org.freedesktop.DBus org.freedesktop.secrets" "org.freedesktop.systemd1" 0
keyring_case startable "org.freedesktop.DBus" "org.freedesktop.secrets" 0
keyring_case no-bus none none 0
pass "Linux: notes a missing keyring in one line, says nothing when one is there or the bus cannot be asked, and always installs"

# --- truncated download does nothing -----------------------------------------
DEST="$WORK/dest-truncated"
mkdir -p "$DEST"
sed -e '$d' scripts/install.sh >"$WORK/install-no-call.sh"
if ! OUT=$(env DELU_BETA_URL="$BASE" DELU_BETA_DEST="$DEST" sh <"$WORK/install-no-call.sh" 2>&1); then
  fail "truncated installer (no main call) failed loudly instead of doing nothing: $OUT"
fi
[ ! -e "$DEST/Delupad.app" ] || fail "truncated installer (no main call) installed something"
printf '%s' "$OUT" | grep -q "Downloading" && fail "truncated installer (no main call) started downloading: $OUT" || true
head -c 2000 scripts/install.sh >"$WORK/install-cut.sh"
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

echo "test-install: all cases passed"
