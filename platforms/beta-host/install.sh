#!/bin/sh
# Delupad closed-beta installer for macOS.
#
#   curl -fsSL --proto =https --tlsv1.2 https://beta.example.com/downloads/install.sh | sh
#
# Downloads the current beta disk image for this Mac's chip, checks it
# against SHA256SUMS from the same host, mounts it, checks the app
# signature, and puts Delupad.app in the Applications folder. It refuses
# to run while Delupad is open, and installs nothing if any check fails.
# Downloading with curl means the files carry no quarantine flag, so
# macOS does not block the first launch of this unsigned tester build.
# All logic lives in main(), called on the last line: if this download
# is truncated, sh never reaches the call and nothing runs or installs.
#
# Overrides (used by scripts/test-beta-host.sh):
#   DELU_BETA_URL    download base (default: https://beta.example.com/downloads)
#   DELU_BETA_DEST   install folder (default: /Applications)
#   DELU_BETA_ARCH   arm64 or x86_64 (default: this Mac's chip)
set -eu
main() {

# The one written home of the download address: scripts/lib/beta-host.sh reads this line,
# and the beta downloads Worker (platforms/beta-host/worker/src/host.ts) serves under its path.
BASE_URL=${DELU_BETA_URL:-https://beta.example.com/downloads}
BASE_URL=${BASE_URL%/}
DEST=${DELU_BETA_DEST:-/Applications}

die() {
    printf 'Delupad install: %s\n' "$1" >&2
    exit 1
}

step() {
    printf '%s\n' "$1"
}

# True when the Delupad copy being replaced is the one running. Matching
# the destination path (not any process named delu-pad) keeps an unrelated
# dev build elsewhere on the machine from blocking a tester install.
app_running() {
    pgrep -f "$DEST/Delupad.app/Contents/MacOS/delu-pad" >/dev/null 2>&1
}

command -v curl >/dev/null 2>&1 || die "curl is missing, so this installer cannot download Delupad. Install the disk image by hand instead (see the tester guide)."
command -v hdiutil >/dev/null 2>&1 || die "hdiutil is missing, so this installer cannot open the Delupad disk image."
[ "$(uname -s)" = "Darwin" ] || die "This installer is for macOS only."

ARCH=${DELU_BETA_ARCH:-$(uname -m)}
case $ARCH in
    arm64 | aarch64) ARCH=arm64 ;;
    x86_64 | amd64) ARCH=x86_64 ;;
    *) die "This Mac's chip ($ARCH) has no beta build. Ask for a build for your Mac, or install by hand if one was sent to you." ;;
esac

if app_running; then
    die "Delupad is running. Quit Delupad completely, then run this installer again. Nothing was changed."
fi

WORK=$(mktemp -d "${TMPDIR:-/tmp}/delupad-install.XXXXXX")
MOUNTED=""
cleanup() {
    if [ -n "$MOUNTED" ]; then
        hdiutil detach "$MOUNTED" >/dev/null 2>&1 || true
    fi
    # If we died between moving the old copy aside and moving the new one
    # in, put the old copy back so $DEST never ends up with no Delupad.
    if [ -n "${BACKUP:-}" ] && [ -e "${BACKUP:-}" ] && [ ! -e "$DEST/Delupad.app" ]; then
        # Same privileges as the replace that moved the old copy aside:
        # a plain mv could not roll back a sudo replace.
        if [ "${USE_SUDO:-0}" = 1 ] && command -v sudo >/dev/null 2>&1; then
            sudo mv "${BACKUP:-}" "$DEST/Delupad.app" >/dev/null 2>&1 || true
        else
            mv "${BACKUP:-}" "$DEST/Delupad.app" >/dev/null 2>&1 || true
        fi
    fi
    rm -rf "$WORK"
}
trap cleanup EXIT INT TERM

download() {
    # $1 = url, $2 = local file, $3 = what it is, in plain words.
    # Downloads are https-only with TLS 1.2 minimum, redirects included
    # (--proto =https also forbids downgrading to http on a redirect).
    # Plain http is accepted only for a loopback base, which exists solely
    # so scripts/test-beta-host.sh can serve fixtures on this machine.
    step "Downloading $3..."
    case $1 in
        https://*)
            curl -fsSL --retry 3 --proto =https --tlsv1.2 -o "$2" "$1" ;;
        http://127.0.0.1:* | http://localhost:*)
            curl -fsSL --retry 3 --proto =http -o "$2" "$1" ;;
        *)
            die "Refusing to download $3 from a non-https address ($1). Nothing was changed." ;;
    esac || die "Could not download $3 from $BASE_URL. Check your connection and run this installer again. Nothing was changed."
}

download "$BASE_URL/SHA256SUMS" "$WORK/SHA256SUMS" "the SHA256SUMS file"

LINE=$(awk -v want="-macos-$ARCH-" 'index($0, want) { print; exit }' "$WORK/SHA256SUMS")
[ -n "$LINE" ] || die "No beta build for a $ARCH Mac is listed in SHA256SUMS on $BASE_URL. Nothing was changed."
EXPECTED=$(printf '%s\n' "$LINE" | awk '{ print $1 }')
KEY=$(printf '%s\n' "$LINE" | awk '{ print $2 }')
case $EXPECTED in
    *[!0-9a-f]* | "") die "The SHA256SUMS file on $BASE_URL does not look right, so nothing was downloaded or changed." ;;
esac
[ ${#EXPECTED} -eq 64 ] || die "The SHA256SUMS file on $BASE_URL does not look right, so nothing was downloaded or changed."
case $KEY in
    "" | /* | *".."* ) die "The SHA256SUMS file on $BASE_URL does not look right, so nothing was downloaded or changed." ;;
esac
IMAGE_NAME=$(basename "$KEY")
step "Found the current beta for your Mac: $IMAGE_NAME"

download "$BASE_URL/$KEY" "$WORK/$IMAGE_NAME" "$IMAGE_NAME"

ACTUAL=$(shasum -a 256 "$WORK/$IMAGE_NAME" | awk '{ print $1 }')
if [ "$ACTUAL" != "$EXPECTED" ]; then
    die "The download does not match SHA256SUMS (expected $EXPECTED, got $ACTUAL), so it may be damaged or changed in transit. Nothing was installed. Run this installer again; if it keeps failing, tell the person who sent you the beta link."
fi
step "Check passed: the download matches SHA256SUMS."

MOUNT="$WORK/mount"
mkdir -p "$MOUNT"
hdiutil attach -readonly -nobrowse -noautoopen -mountpoint "$MOUNT" "$WORK/$IMAGE_NAME" >/dev/null || die "Could not open the downloaded disk image. Nothing was installed."
MOUNTED=$MOUNT
[ -d "$MOUNT/Delupad.app" ] || die "The disk image opens, but it does not contain Delupad.app. Nothing was installed."
codesign --verify --deep --strict "$MOUNT/Delupad.app" >/dev/null 2>&1 || die "The app signature check failed, so Delupad was not installed. Run this installer again; if it keeps failing, tell the person who sent you the beta link."

if app_running; then
    die "Delupad started while the installer was running. Quit Delupad completely, then run this installer again. Nothing was changed."
fi

step "Putting Delupad in $DEST..."
mkdir -p "$DEST" 2>/dev/null || die "Cannot create $DEST, so Delupad was not installed."
STAGED="$DEST/.Delupad.app.new.$$"
BACKUP="$DEST/.Delupad.app.old.$$"
USE_SUDO=0
if [ ! -w "$DEST" ]; then
    command -v sudo >/dev/null 2>&1 || die "$DEST is not writable and sudo is missing, so Delupad was not installed."
    USE_SUDO=1
fi
with_sudo() {
    if [ "$USE_SUDO" -eq 1 ]; then
        sudo "$@"
    else
        "$@"
    fi
}
# Stage the new copy beside the old one first; the old app stays untouched
# until the new copy is fully in place. The swap is two renames inside the
# same folder: old app aside, new app in. If the second rename fails, the
# old app is put back (cleanup() does the same if we die in between).
with_sudo rm -rf "$STAGED" "$BACKUP" || die "Could not clear the old staging folders in $DEST. Nothing was changed."
with_sudo ditto "$MOUNT/Delupad.app" "$STAGED" || die "Could not copy Delupad into $DEST. Nothing was installed."
if [ -e "$DEST/Delupad.app" ]; then
    with_sudo mv "$DEST/Delupad.app" "$BACKUP" || die "Could not move the old Delupad aside in $DEST. Nothing was changed; the new copy is staged at $STAGED."
fi
if ! with_sudo mv "$STAGED" "$DEST/Delupad.app"; then
    if [ -e "$BACKUP" ]; then
        with_sudo mv "$BACKUP" "$DEST/Delupad.app" || true
        die "Could not finish putting Delupad in $DEST. The old copy is back in place."
    fi
    die "Could not finish putting Delupad in $DEST. Nothing was installed."
fi
if [ -e "$BACKUP" ]; then
    with_sudo rm -rf "$BACKUP" || step "Note: the old Delupad copy is still at $BACKUP and can be deleted by hand."
fi
xattr -dr com.apple.quarantine "$DEST/Delupad.app" >/dev/null 2>&1 || true

step ""
step "Delupad is installed in $DEST."
step "Open Delupad from your Applications folder. The build file was $IMAGE_NAME."
step "To update later, quit Delupad and run this installer again. There is no in-app updater in this beta."
}

main "$@"
