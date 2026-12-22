#!/bin/sh
# Delupad beta installer for macOS and Linux.
#
#   curl -fsSL https://<install host>/install.sh | sh
#
# The install host is named in one place, scripts/INSTALL_HOST. This script is all
# it serves: the files themselves come from the GitHub Releases of zyizmoi/delupad.
#
# macOS: downloads the current beta disk image for this Mac's chip, checks it
# against the SHA256SUMS file of the same release, mounts it, checks the app signature,
# and puts Delupad.app in the Applications folder. Downloading with curl means
# the files carry no quarantine flag, so macOS does not block the first launch
# of this unsigned tester build.
#
# Linux (x86_64 and aarch64): downloads the current beta tarball for this
# computer's chip, checks it against the SHA256SUMS file of the same release, and
# installs it for your user only, no sudo: the app in ~/.local/delupad.app,
# links to delu-pad and delu in ~/.local/bin, a menu entry in
# ~/.local/share/applications and its icons in ~/.local/share/icons (the
# XDG folders; XDG_DATA_HOME is honoured). The tarball, not the AppImage,
# because it needs no FUSE and no extra tools; Zed's installer also unpacks
# a tarball per user into ~/.local.
#
# Either way it refuses to run while Delupad is open, and installs nothing if
# any check fails. All logic lives in main(), called on the last line: if this
# download is truncated, sh never reaches the call and nothing runs or installs.
#
# Overrides (used by scripts/test-install.sh):
#   DELU_BETA_TAG    the release to install, such as v0.2.0-beta.3 (default: the latest release)
#   DELU_BETA_URL    the releases address (default: https://github.com/zyizmoi/delupad/releases)
#   DELU_BETA_DEST   install folder (default: /Applications on macOS, ~/.local on Linux)
#   DELU_BETA_ARCH   arm64 or x86_64 on macOS, aarch64 or x86_64 on Linux (default: this computer's chip)
#   DELU_BETA_OS     Darwin or Linux (default: uname -s)
set -eu
main() {

die() {
    printf 'Delupad install: %s\n' "$1" >&2
    exit 1
}

# The one written home of where the files come from: scripts/lib/beta-host.sh reads this line.
# A release keeps its files flat, as GitHub does: <releases>/latest/download/<file> for the latest
# release, <releases>/download/<tag>/<file> for one tag.
RELEASES_URL=${DELU_BETA_URL:-https://github.com/zyizmoi/delupad/releases}
RELEASES_URL=${RELEASES_URL%/}
TAG=${DELU_BETA_TAG:-}
case $TAG in
    "") FILES_URL=$RELEASES_URL/latest/download ;;
    *[!A-Za-z0-9._+-]*) die "DELU_BETA_TAG has a character a release name cannot have. Nothing was changed." ;;
    v*) FILES_URL=$RELEASES_URL/download/$TAG ;;
    *) FILES_URL=$RELEASES_URL/download/v$TAG ;;
esac

step() {
    printf '%s\n' "$1"
}

command -v curl >/dev/null 2>&1 || die "curl is missing, so this installer cannot download Delupad. Install Delupad by hand instead (see the tester guide)."
case ${DELU_BETA_OS:-$(uname -s)} in
    Darwin)
        OS=macos
        command -v hdiutil >/dev/null 2>&1 || die "hdiutil is missing, so this installer cannot open the Delupad disk image."
        ;;
    Linux) OS=linux ;;
    *) die "This installer is for macOS and Linux only." ;;
esac

ARCH=${DELU_BETA_ARCH:-$(uname -m)}
if [ "$OS" = macos ]; then
    case $ARCH in
        arm64 | aarch64) ARCH=arm64 ;;
        x86_64 | amd64) ARCH=x86_64 ;;
        *) die "This Mac's chip ($ARCH) has no beta build. Ask for a build for your Mac, or install by hand if one was sent to you." ;;
    esac
    DEST=${DELU_BETA_DEST:-/Applications}
    TARGET="$DEST/Delupad.app"
    RUNNING_BINARY="$TARGET/Contents/MacOS/delu-pad"
else
    case $ARCH in
        arm64 | aarch64) ARCH=aarch64 ;;
        x86_64 | amd64) ARCH=x86_64 ;;
        *) die "This computer's chip ($ARCH) has no beta build. Ask for a build for your computer, or install by hand if one was sent to you." ;;
    esac
    [ -n "${HOME:-}" ] && [ -d "$HOME" ] || die "Your home folder is not set, so this installer does not know where to put Delupad. Nothing was changed."
    DEST=${DELU_BETA_DEST:-$HOME/.local}
    TARGET="$DEST/delupad.app"
    RUNNING_BINARY="$TARGET/bin/delu-pad"
    # XDG Base Directory spec: the data home must be an absolute path, else use the default.
    DATA_HOME=${XDG_DATA_HOME:-}
    case $DATA_HOME in
        /*) ;;
        *) DATA_HOME=$HOME/.local/share ;;
    esac
fi

# True when the Delupad copy being replaced is the one running. Matching
# the destination path (not any process named delu-pad) keeps an unrelated
# dev build elsewhere on the machine from blocking a tester install. On
# Linux a program started through the link in ~/.local/bin shows the link's
# name, not the real path, so /proc/<pid>/exe is read first.
app_running() {
    if [ "$OS" = linux ]; then
        for exe in /proc/[0-9]*/exe; do
            [ "$(readlink "$exe" 2>/dev/null)" = "$RUNNING_BINARY" ] && return 0
        done
    fi
    pgrep -f "$RUNNING_BINARY" >/dev/null 2>&1
}

if app_running; then
    die "Delupad is running. Quit Delupad completely, then run this installer again. Nothing was changed."
fi

sha256_of() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | awk '{ print $1 }'
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$1" | awk '{ print $1 }'
    else
        die "Neither sha256sum nor shasum is installed, so this installer cannot check the download. Nothing was changed."
    fi
}

WORK=$(mktemp -d "${TMPDIR:-/tmp}/delupad-install.XXXXXX")
MOUNTED=""
BACKUP=""
STAGED=""
USE_SUDO=0
cleanup() {
    if [ -n "$MOUNTED" ]; then
        hdiutil detach "$MOUNTED" >/dev/null 2>&1 || true
    fi
    # If we died between moving the old copy aside and moving the new one
    # in, put the old copy back so $DEST never ends up with no Delupad.
    if [ -n "$BACKUP" ] && [ -e "$BACKUP" ] && [ ! -e "$TARGET" ]; then
        # Same privileges as the replace that moved the old copy aside:
        # a plain mv could not roll back a sudo replace.
        if [ "$USE_SUDO" = 1 ] && command -v sudo >/dev/null 2>&1; then
            sudo mv "$BACKUP" "$TARGET" >/dev/null 2>&1 || true
        else
            mv "$BACKUP" "$TARGET" >/dev/null 2>&1 || true
        fi
    fi
    # Linux: a half-copied new tree that never got moved in.
    if [ "$OS" = linux ] && [ -n "$STAGED" ]; then
        rm -rf "$STAGED"
    fi
    rm -rf "$WORK"
}
trap cleanup EXIT INT TERM

download() {
    # $1 = url, $2 = local file, $3 = what it is, in plain words.
    # Downloads are https-only with TLS 1.2 minimum, redirects included
    # (--proto =https also forbids downgrading to http on a redirect).
    # Plain http is accepted only for a loopback address, which exists solely
    # so scripts/test-install.sh can serve fixtures on this machine.
    step "Downloading $3..."
    case $1 in
        https://*)
            curl -fsSL --retry 3 --proto =https --tlsv1.2 -o "$2" "$1" ;;
        http://127.0.0.1:* | http://localhost:*)
            curl -fsSL --retry 3 --proto =http -o "$2" "$1" ;;
        *)
            die "Refusing to download $3 from a non-https address ($1). Nothing was changed." ;;
    esac || die "Could not download $3 from $RELEASES_URL. Check your connection and run this installer again. Nothing was changed."
}

download "$FILES_URL/SHA256SUMS" "$WORK/SHA256SUMS" "the SHA256SUMS file"

if [ "$OS" = macos ]; then
    LINE=$(awk -v want="-macos-$ARCH-" 'index($0, want) { print; exit }' "$WORK/SHA256SUMS")
    [ -n "$LINE" ] || die "No beta build for a $ARCH Mac is listed in SHA256SUMS of this release. Nothing was changed."
else
    LINE=$(awk -v want="-$ARCH.tar.gz" 'length($2) > length(want) && substr($2, length($2) - length(want) + 1) == want { print; exit }' "$WORK/SHA256SUMS")
    [ -n "$LINE" ] || die "No beta build for a $ARCH Linux computer is listed in SHA256SUMS of this release. Nothing was changed."
fi
EXPECTED=$(printf '%s\n' "$LINE" | awk '{ print $1 }')
KEY=$(printf '%s\n' "$LINE" | awk '{ print $2 }')
case $EXPECTED in
    *[!0-9a-f]* | "") die "The SHA256SUMS file of this release does not look right, so nothing was downloaded or changed." ;;
esac
[ ${#EXPECTED} -eq 64 ] || die "The SHA256SUMS file of this release does not look right, so nothing was downloaded or changed."
case $KEY in
    "" | */* | *".."* ) die "The SHA256SUMS file of this release does not look right, so nothing was downloaded or changed." ;;
esac
IMAGE_NAME=$(basename "$KEY")
if [ "$OS" = macos ]; then
    step "Found the current beta for your Mac: $IMAGE_NAME"
else
    step "Found the current beta for your computer: $IMAGE_NAME"
fi

download "$FILES_URL/$KEY" "$WORK/$IMAGE_NAME" "$IMAGE_NAME"

ACTUAL=$(sha256_of "$WORK/$IMAGE_NAME")
if [ "$ACTUAL" != "$EXPECTED" ]; then
    die "The download does not match SHA256SUMS (expected $EXPECTED, got $ACTUAL), so it may be damaged or changed in transit. Nothing was installed. Run this installer again; if it keeps failing, tell the person who sent you the beta link."
fi
step "Check passed: the download matches SHA256SUMS."

install_macos() {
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
if [ -e "$TARGET" ]; then
    with_sudo mv "$TARGET" "$BACKUP" || die "Could not move the old Delupad aside in $DEST. Nothing was changed; the new copy is staged at $STAGED."
fi
if ! with_sudo mv "$STAGED" "$TARGET"; then
    if [ -e "$BACKUP" ]; then
        with_sudo mv "$BACKUP" "$TARGET" || true
        die "Could not finish putting Delupad in $DEST. The old copy is back in place."
    fi
    die "Could not finish putting Delupad in $DEST. Nothing was installed."
fi
if [ -e "$BACKUP" ]; then
    with_sudo rm -rf "$BACKUP" || step "Note: the old Delupad copy is still at $BACKUP and can be deleted by hand."
fi
xattr -dr com.apple.quarantine "$TARGET" >/dev/null 2>&1 || true

step ""
step "Delupad is installed in $DEST."
step "Open Delupad from your Applications folder. The build file was $IMAGE_NAME."
step "To update later, quit Delupad and run this installer again. There is no in-app updater in this beta."
}

# True when this desktop session has no keyring: nothing on its bus offers the Secret Service
# (GNOME Keyring, KWallet and others do), running or ready to start. False when the bus cannot be
# asked, such as in a terminal without a desktop session: then nothing is known, so nothing is said.
keyring_missing() {
    command -v dbus-send >/dev/null 2>&1 || return 1
    NAMES=""
    for method in ListNames ListActivatableNames; do
        REPLY_TEXT=$(dbus-send --session --print-reply --reply-timeout=2000 --dest=org.freedesktop.DBus /org/freedesktop/DBus "org.freedesktop.DBus.$method" 2>/dev/null) || return 1
        NAMES="$NAMES $REPLY_TEXT"
    done
    case $NAMES in
        *'"org.freedesktop.secrets"'*) return 1 ;;
    esac
    return 0
}

install_linux() {
command -v tar >/dev/null 2>&1 || die "tar is missing, so this installer cannot unpack Delupad. Nothing was installed."
UNPACK="$WORK/unpack"
mkdir -p "$UNPACK"
tar -xzf "$WORK/$IMAGE_NAME" -C "$UNPACK" >/dev/null 2>&1 || die "Could not unpack the download. Nothing was installed. Run this installer again; if it keeps failing, tell the person who sent you the beta link."
set -- "$UNPACK"/*
[ $# -eq 1 ] && [ -d "$1" ] || die "The download does not have the layout this installer expects. Nothing was installed. Tell the person who sent you the beta link."
TOP=$1
for part in bin/delu-pad bin/delu share/applications/app.delu.pad.desktop; do
    [ -f "$TOP/$part" ] || die "The download is missing $part. Nothing was installed. Tell the person who sent you the beta link."
done
[ -x "$TOP/bin/delu-pad" ] && [ -x "$TOP/bin/delu" ] || die "The download's programs are not executable. Nothing was installed. Tell the person who sent you the beta link."

# A program that cannot find its system libraries fails at launch with a cryptic
# loader line; say which ones are missing now, while nothing has been changed.
if command -v ldd >/dev/null 2>&1; then
    MISSING=$(ldd "$TOP/bin/delu-pad" 2>/dev/null | awk '/not found/ { printf "%s ", $1 }')
    [ -z "$MISSING" ] || die "Delupad needs system libraries this computer does not have yet: ${MISSING% }. Install them with your package manager (search for each name), then run this installer again. Nothing was installed."
fi

# The menu entry starts the installed copy by its full path, so it works whether or not
# ~/.local/bin is on the PATH (Zed's installer does the same).
EXEC_PATH="$TARGET/bin/delu-pad"
case $EXEC_PATH in
    *'"'* | *'`'* | *'$'* | *'\'* | *'%'*) die "The folder $DEST has a character in its name that a menu entry cannot hold. Nothing was installed. Use a different folder (DELU_BETA_DEST)." ;;
    *' '*) EXEC_PATH="\"$EXEC_PATH\"" ;;
esac
EXEC_PATH=$EXEC_PATH awk '
    /^Exec=delu-pad( |$)/ { print "Exec=" ENVIRON["EXEC_PATH"] substr($0, 14); next }
    { print }
' "$TOP/share/applications/app.delu.pad.desktop" >"$WORK/app.delu.pad.desktop" || die "Could not prepare the menu entry. Nothing was installed."
grep -qF "Exec=$EXEC_PATH" "$WORK/app.delu.pad.desktop" || die "The download's menu entry has an Exec line this installer does not know. Nothing was installed. Tell the person who sent you the beta link."

BIN_DIR="$DEST/bin"
APPS_DIR="$DATA_HOME/applications"
ICONS_DIR="$DATA_HOME/icons"
for name in delu-pad delu; do
    if [ -e "$BIN_DIR/$name" ] || [ -L "$BIN_DIR/$name" ]; then
        [ -L "$BIN_DIR/$name" ] || die "$BIN_DIR/$name already exists and is not a link made by this installer, so Delupad was not installed. Move it away and run this installer again."
    fi
done

if app_running; then
    die "Delupad started while the installer was running. Quit Delupad completely, then run this installer again. Nothing was changed."
fi

step "Putting Delupad in $TARGET..."
mkdir -p "$DEST" "$BIN_DIR" "$APPS_DIR" "$ICONS_DIR" 2>/dev/null || die "Cannot create the folders for Delupad under $DEST and $DATA_HOME. Nothing was installed."
STAGED="$DEST/.delupad.app.new.$$"
BACKUP="$DEST/.delupad.app.old.$$"
rm -rf "$STAGED" "$BACKUP" || die "Could not clear the old staging folders in $DEST. Nothing was changed."
# Stage the new copy beside the old one first; the old copy stays untouched until
# the new one is fully copied. The swap is two renames inside the same folder, and
# the old copy is put back if the second fails (cleanup() does the same if we die in between).
cp -R "$TOP" "$STAGED" || die "Could not copy Delupad into $DEST. Nothing was installed."
if [ -e "$TARGET" ]; then
    mv "$TARGET" "$BACKUP" || die "Could not move the old Delupad aside in $DEST. Nothing was changed."
fi
if ! mv "$STAGED" "$TARGET"; then
    if [ -e "$BACKUP" ]; then
        mv "$BACKUP" "$TARGET" || true
        die "Could not finish putting Delupad in $DEST. The old copy is back in place."
    fi
    die "Could not finish putting Delupad in $DEST. Nothing was installed."
fi
STAGED=""
if [ -e "$BACKUP" ]; then
    rm -rf "$BACKUP" || step "Note: the old Delupad copy is still at $BACKUP and can be deleted by hand."
    BACKUP=""
fi

for name in delu-pad delu; do
    ln -sfn "$TARGET/bin/$name" "$BIN_DIR/$name" || die "Delupad is in $TARGET, but the link $BIN_DIR/$name could not be made."
done
cp "$WORK/app.delu.pad.desktop" "$APPS_DIR/.app.delu.pad.desktop.$$" && mv -f "$APPS_DIR/.app.delu.pad.desktop.$$" "$APPS_DIR/app.delu.pad.desktop" || die "Delupad is in $TARGET, but its menu entry could not be written to $APPS_DIR."
for icon in "$TARGET"/share/icons/hicolor/*/apps/app.delu.pad.png; do
    [ -f "$icon" ] || continue
    size=$(basename "$(dirname "$(dirname "$icon")")")
    mkdir -p "$ICONS_DIR/hicolor/$size/apps" && cp "$icon" "$ICONS_DIR/hicolor/$size/apps/.app.delu.pad.png.$$" && mv -f "$ICONS_DIR/hicolor/$size/apps/.app.delu.pad.png.$$" "$ICONS_DIR/hicolor/$size/apps/app.delu.pad.png" || die "Delupad is in $TARGET, but its icon could not be written to $ICONS_DIR."
done
# Best effort: lets the desktop pick up the menu entry and the file types at once.
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$APPS_DIR" >/dev/null 2>&1 || true
fi

step ""
step "Delupad is installed in $TARGET."
step "Open Delupad from your applications menu. The build file was $IMAGE_NAME."
case ":${PATH:-}:" in
    *":$BIN_DIR:"*) step "From a terminal, type delu-pad." ;;
    *) step "From a terminal, type $BIN_DIR/delu-pad (add $BIN_DIR to your PATH to type just delu-pad)." ;;
esac
step "To update later, quit Delupad and run this installer again. There is no in-app updater in this beta."
# A note, never a stop: Delupad works without one and asks for keys again after you quit.
if keyring_missing; then
    step "Note: no keyring found, so Delupad keeps API keys only until you quit. GNOME Keyring or KWallet remembers them."
fi
}

if [ "$OS" = macos ]; then
    install_macos
else
    install_linux
fi
}

main "$@"
