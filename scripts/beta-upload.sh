#!/usr/bin/env bash
# Upload a closed-beta file set (macOS disk images and Linux packages) to the R2
# bucket behind beta.example.com (docs/beta/hosting.md). Preparation only
# until the owner says go: with no flag the script is a dry run and prints the plan.
#
#   scripts/beta-upload.sh <file> [more files]
#   scripts/beta-upload.sh --go <file> [...]
#
# Each file is one of:
#   delu-pad-<version>+<stamp>-macos-<arch>-unsigned.dmg   a beta package from scripts/beta-mac.sh
#                                (or scripts/release.sh with SIGNING_IDENTITY=- and DELU_APP_FEATURES=beta)
#   delu-pad-<version>+<stamp>-<arch>.tar.gz               the Linux tarball install.sh installs
#   delu-pad-<version>+<stamp>-<arch>.AppImage             the Linux AppImage
# with <arch> arm64 or x86_64 for a disk image and aarch64 or x86_64 for a Linux
# package, at most one file per kind and arch, and its .sha256 sidecar (written by
# release.sh and package-linux.sh) must still match. The Flatpak and the APK are not
# uploaded: they go to testers privately. Every file must also be a numbered beta version
# (0.2.0-beta.1), every disk image must pass the installer-window layout check
# (platforms/macos/check-dmg.sh: the mounted .DS_Store, background and icon positions must
# match dmg-layout.env), and every file must pass the key scan below (xtask guard
# no-dev-keys plus oc_sk_/sk- patterns on the shipped binaries: the mounted app for a disk
# image, the unpacked bin/ for a tarball, usr/bin of the AppImage's squashfs, which needs
# unsquashfs and python3); the script refuses before uploading anything when any check
# fails, in dry-run mode too.
#
# Uploads, in this order, through the signed-in cf CLI (cf r2 objects put;
# the cf session for the maintainer-cloudflare-account account is already on this machine):
#   1. releases/<version>/<file>           (immutable objects: disk images, tarballs, AppImages)
#   2. tester-guide.md                     (docs/beta/tester-guide.md)
#   3. SHA256SUMS                          (current set, <sha>  <key> lines)
#   4. install.sh                          (platforms/beta-host/install.sh)
# SHA256SUMS and install.sh go last, so a tester can never be pointed at
# a disk image that is not uploaded yet. No secret is printed or stored
# by this script: cf uses its own signed-in session (see hosting.md;
# DELU_BETA_CF_PROFILE selects a cf profile). cf r2 objects put cannot set
# per-object Cache-Control, so the plan prints the cache headers the beta
# downloads Worker sets per response (releases: 1 year immutable;
# install.sh/SHA256SUMS/tester-guide.md: 60s). No Cache Rules to create.
# With --feed-dir <staging> (from scripts/release-feed.sh --go), the same call also
# uploads the signed update archives (releases/<version>/<zip|delta>), then
# appcast.xml, the notes page and beta.json last-but-one (install.sh stays last):
# artifacts land before any pointer moves, so no client can discover a release whose
# files are not there yet. The feed dir's version must match the uploaded files', every
# macOS archive's arch must be among them, and the appcast must carry an enclosure
# signature. Dry-run validates all of it and uploads nothing.
set -euo pipefail
export PATH="$HOME/.cargo/bin:$PATH"
cd "$(dirname "${BASH_SOURCE[0]}")/.."
. scripts/lib/beta-host.sh
beta_host_load
# A leaked packaging preview switch must never weaken the layout check below.
unset DMG_PLAIN DMG_BG_TIFF DMG_EXPECT_BG_TIFF

BUCKET=${DELU_BETA_BUCKET:-delupad-beta}
GUIDE=docs/beta/tester-guide.md
INSTALLER=platforms/beta-host/install.sh
GO=0
FEED_DIR=""
DMGS=()
LINUX_FILES=()

die() { echo "beta-upload.sh: $*" >&2; exit 1; }

# cf r2 objects put has no per-object Cache-Control flag, so caching for
# the hostname is set by the beta downloads Worker per response (see
# docs/beta/hosting.md). Printed in the plan and after every --go upload
# so the headers are never silently skipped.
print_cache_note() {
  local p=$BETA_PATH_PREFIX
  printf 'beta-upload.sh: caching is set by the beta downloads Worker per response\n'
  printf '  (platforms/beta-host/worker/, docs/beta/hosting.md; every file is served at %s):\n' "$BETA_BASE_URL"
  printf '  - %s/releases/<version>/<dmg|tar.gz|AppImage>   -> Cache-Control: public, max-age=31536000, immutable\n' "$p"
  printf '  - %s/install.sh, %s/SHA256SUMS, %s/tester-guide.md   -> Cache-Control: public, max-age=60\n' "$p" "$p" "$p"
  printf '  - %s/beta/appcast.xml, %s/beta/beta.json, %s/notes/<version>.html   -> Cache-Control: public, max-age=60\n' "$p" "$p" "$p"
  printf 'No Cache Rules to create for beta.example.com.\n'
}

while [ $# -gt 0 ]; do
  arg=$1
  case $arg in
    --go) GO=1 ;;
    --dry-run) GO=0 ;;
    --feed-dir)
      [ $# -ge 2 ] || die "--feed-dir needs a staging directory (scripts/release-feed.sh --go)"
      FEED_DIR=$2
      shift
      ;;
    -h | --help | help)
      sed -n '2,/^set -euo pipefail$/p' "${BASH_SOURCE[0]}" | sed '$d' | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    -*) die "unknown option '$arg' (options: --go, --dry-run, --feed-dir <dir>)" ;;
    *.tar.gz | *.AppImage) LINUX_FILES+=("$arg") ;;
    *) DMGS+=("$arg") ;;
  esac
  shift
done
[ $((${#DMGS[@]} + ${#LINUX_FILES[@]})) -gt 0 ] || die "give at least one beta file (an unsigned macos .dmg, or a Linux .tar.gz or .AppImage); nothing was uploaded"
[ -f "$GUIDE" ] || die "$GUIDE is missing"
[ -f "$INSTALLER" ] || die "$INSTALLER is missing"

version_of() {
  # delu-pad-<version>+<build time>... -> <version>
  local base=${1##*/}
  base=${base#delu-pad-}
  printf '%s' "${base%%+*}"
}

# Scan the shipped binaries of one upload file for a baked-in owner key before it can be
# uploaded: the release guard (no dev-key reader, no baked personal key, no dev-proxy
# entries) on each binary, plus a raw search for credential-shaped oc_sk_ tokens (the
# prefix plus at least 20 token characters, the same floor as sk-, so copy such as "Paste
# your oc_sk_ key" or two strings packed side by side in the binary, "oc_sk_" then
# "sk-Not…", do not match) and sk- tokens (a boundary, then at least 20 alphanumerics, so
# CSS-token lookalikes inside ordinary strings do not match). Returns non-zero when the
# scan fails.
# scan_binary <binary> <file the binary came from>
scan_binary() {
  local bin=$1 source=${2##*/} rc=0
  scripts/xtask.sh guard no-dev-keys --no-build "$bin" >/dev/null || rc=1
  if LC_ALL=C grep -a -E -q 'oc_sk_[A-Za-z0-9_-]{20,}' "$bin"; then
    echo "beta-upload.sh: oc_sk_ key pattern found in ${bin##*/} inside $source" >&2
    rc=1
  fi
  if LC_ALL=C grep -a -E -q '(^|[^A-Za-z0-9_-])sk-[A-Za-z0-9]{20,}([^A-Za-z0-9_-]|$)' "$bin"; then
    echo "beta-upload.sh: credential-shaped sk- pattern found in ${bin##*/} inside $source" >&2
    rc=1
  fi
  return $rc
}

# scan_dmg: mount the disk image read-only and scan both shipped binaries.
scan_dmg() {
  local dmg=$1 mount="" bin rc=0
  mount=$(mktemp -d "${TMPDIR:-/tmp}/delu-beta-scan.XXXXXX")
  if ! hdiutil attach -readonly -nobrowse -noautoopen -mountpoint "$mount" "$dmg" >/dev/null 2>&1; then
    rm -rf "$mount"
    echo "beta-upload.sh: could not mount ${dmg##*/} to scan it; refusing to upload an unscanned image" >&2
    return 1
  fi
  for bin in "$mount/Delupad.app/Contents/MacOS/delu-pad" "$mount/Delupad.app/Contents/MacOS/delu"; do
    if [ ! -f "$bin" ]; then
      echo "beta-upload.sh: ${dmg##*/} has no executable at ${bin#"$mount"/}; refusing" >&2
      rc=1
      continue
    fi
    scan_binary "$bin" "$dmg" || rc=1
  done
  hdiutil detach "$mount" >/dev/null 2>&1 || true
  rmdir "$mount" 2>/dev/null || rm -rf "$mount"
  return $rc
}

# scan_linux: unpack the shipped binaries of a Linux tarball (<top>/bin/) or AppImage (usr/bin/
# of its squashfs payload, found past the ELF runtime: the end of the section header table,
# as the AppImage runtime itself computes it) into a temporary folder and scan them.
scan_linux() {
  local file=$1 work bin rc=0 offset
  work=$(mktemp -d "${TMPDIR:-/tmp}/delu-beta-scan.XXXXXX")
  case $file in
    *.tar.gz)
      if ! tar -xzf "$file" -C "$work" 2>/dev/null; then
        rm -rf "$work"
        echo "beta-upload.sh: could not unpack ${file##*/} to scan it; refusing to upload an unscanned package" >&2
        return 1
      fi
      for bin in "$work"/*/bin/delu-pad "$work"/*/bin/delu; do
        [ -f "$bin" ] || { echo "beta-upload.sh: ${file##*/} has no executable at bin/${bin##*/}; refusing" >&2; rc=1; continue; }
        scan_binary "$bin" "$file" || rc=1
      done
      ;;
    *.AppImage)
      if ! command -v unsquashfs >/dev/null 2>&1; then
        rm -rf "$work"
        echo "beta-upload.sh: unsquashfs is needed to scan ${file##*/} (macOS: brew install squashfs); refusing to upload an unscanned AppImage" >&2
        return 1
      fi
      offset=$(python3 -I -c '
import struct, sys
with open(sys.argv[1], "rb") as f:
    head = f.read(64)
if head[:5] != b"\x7fELF\x02":
    sys.exit(1)
shoff = struct.unpack_from("<Q", head, 0x28)[0]
shentsize, shnum = struct.unpack_from("<HH", head, 0x3A)
print(shoff + shentsize * shnum)
' "$file" 2>/dev/null) || offset=""
      if [ -z "$offset" ] || ! unsquashfs -n -q -o "$offset" -d "$work/payload" "$file" usr/bin >/dev/null 2>&1; then
        rm -rf "$work"
        echo "beta-upload.sh: could not read the payload of ${file##*/} to scan it; refusing to upload an unscanned AppImage" >&2
        return 1
      fi
      for bin in "$work/payload/usr/bin/delu-pad" "$work/payload/usr/bin/delu"; do
        [ -f "$bin" ] || { echo "beta-upload.sh: ${file##*/} has no executable at usr/bin/${bin##*/}; refusing" >&2; rc=1; continue; }
        scan_binary "$bin" "$file" || rc=1
      done
      ;;
  esac
  rm -rf "$work"
  return $rc
}

VERSION=""
ARCHES=""
SUM_LINES=()
KINDS=""
UPLOADS=(${DMGS[@]+"${DMGS[@]}"} ${LINUX_FILES[@]+"${LINUX_FILES[@]}"})
for file in "${UPLOADS[@]}"; do  # nonempty-array
  [ -f "$file" ] || die "$file does not exist"
  base=${file##*/}
  case $base in
    delu-pad-*-macos-arm64-unsigned.dmg) arch=arm64; kind=dmg ;;
    delu-pad-*-macos-x86_64-unsigned.dmg) arch=x86_64; kind=dmg ;;
    delu-pad-*-x86_64.tar.gz) arch=x86_64; kind=tar ;;
    delu-pad-*-aarch64.tar.gz) arch=aarch64; kind=tar ;;
    delu-pad-*-x86_64.AppImage) arch=x86_64; kind=AppImage ;;
    delu-pad-*-aarch64.AppImage) arch=aarch64; kind=AppImage ;;
    *) die "$base is not a beta file (want delu-pad-<version>+<stamp>-macos-arm64|x86_64-unsigned.dmg, or delu-pad-<version>+<stamp>-x86_64|aarch64.tar.gz or .AppImage)" ;;
  esac
  case " $KINDS " in
    *" $kind-$arch "*) die "two $kind files for $arch; give at most one per kind and arch" ;;
  esac
  KINDS="$KINDS $kind-$arch"
  [ "$kind" != dmg ] || ARCHES="$ARCHES $arch"
  v=$(version_of "$base")
  [ -n "$VERSION" ] || VERSION=$v
  [ "$v" = "$VERSION" ] || die "the files disagree on version ($VERSION vs $v); upload one version at a time"
  sum=$(shasum -a 256 "$file" | awk '{print $1}')
  if [ -f "$file.sha256" ]; then
    sidecar=$(awk '{print $1}' "$file.sha256")
    [ "$sidecar" = "$sum" ] || die "$base does not match its .sha256 sidecar; rebuild the beta package instead of uploading this file"
  else
    echo "beta-upload.sh: warning: no .sha256 sidecar beside $base" >&2
  fi
  SUM_LINES+=("$sum  releases/$VERSION/$base")
done

# Only a numbered beta version may be uploaded (0.2.0-beta.1 from the release
# tag): plain, alpha and unnumbered-beta builds are refused, in dry-run too.
case $VERSION in
  *-beta.[0-9]*)
    ;;
  *)
    die "version $VERSION is not a numbered beta version; refusing to upload (build from the v0.2.0-beta.N tag first)" ;;
esac

# Layout check every image first, dry-run included: mount each disk image and
# refuse one whose installer window was not laid out (no .DS_Store, no
# background, or positions that disagree with platforms/macos/dmg-layout.env).
for dmg in ${DMGS[@]+"${DMGS[@]}"}; do
  platforms/macos/check-dmg.sh "$dmg" || die "layout check failed for ${dmg##*/}; refusing to upload it (rebuild the beta package so make-dmg.sh lays out the window)"
  echo "beta-upload.sh: layout check passed for ${dmg##*/}"
done

# Key scan every file before anything is uploaded, dry-run included: mount each disk
# image, or unpack each Linux package, and scan the shipped binaries for a baked-in owner key.
[ -x "${CARGO_TARGET_DIR:-target}/debug/xtask" ] || cargo build -p xtask --locked >/dev/null
for dmg in ${DMGS[@]+"${DMGS[@]}"}; do
  scan_dmg "$dmg" || die "key scan failed for ${dmg##*/}; refusing to upload it"
  echo "beta-upload.sh: key scan passed for ${dmg##*/}"
done
for pkg in ${LINUX_FILES[@]+"${LINUX_FILES[@]}"}; do
  scan_linux "$pkg" || die "key scan failed for ${pkg##*/}; refusing to upload it"
  echo "beta-upload.sh: key scan passed for ${pkg##*/}"
done

# The optional feed staging tree (scripts/release-feed.sh --go): validate it whole
# before anything uploads, dry-run included. Artifacts first, pointers after.
FEED_ARTIFACT_PUTS=()
FEED_POINTER_PUTS=()
if [ -n "$FEED_DIR" ]; then
  [ -d "$FEED_DIR" ] || die "--feed-dir $FEED_DIR is not a directory (run scripts/release-feed.sh --go first)"
  [ -f "$FEED_DIR/appcast.xml" ] || die "$FEED_DIR has no appcast.xml (run scripts/release-feed.sh --go first)"
  [ -f "$FEED_DIR/beta.json" ] || die "$FEED_DIR has no beta.json (run scripts/release-feed.sh --go first)"
  grep -q 'edSignature' "$FEED_DIR/appcast.xml" || die "$FEED_DIR/appcast.xml has no enclosure signature; refusing an unsigned feed"
  python3 - "$FEED_DIR/beta.json" <<'PY' || die "$FEED_DIR/beta.json is not a {payload, signature} envelope; refusing it"
import json, pathlib, sys
env = json.loads(pathlib.Path(sys.argv[1]).read_text(encoding="utf-8"))
assert isinstance(env.get("payload"), str) and isinstance(env.get("signature"), str)
PY
  release_dir="$FEED_DIR/releases/$VERSION"
  [ -d "$release_dir" ] || die "$FEED_DIR/releases/$VERSION is missing; the feed version must match the disk images"
  shopt -s nullglob
  feed_files=("$release_dir"/*)
  shopt -u nullglob
  [ ${#feed_files[@]} -gt 0 ] || die "no update artifacts in $release_dir"
  for f in "${feed_files[@]}"; do  # nonempty-array
    base=${f##*/}
    case $base in
      *"$VERSION"* | *.delta) ;;
      *) die "$base does not belong to $VERSION; refusing to upload a mixed feed" ;;
    esac
    case $base in
      *-macos-arm64*)
        case " $ARCHES " in *" arm64 "*) ;; *) die "$base is arm64 but no arm64 disk image is being uploaded" ;; esac
        ;;
      *-macos-x86_64*)
        case " $ARCHES " in *" x86_64 "*) ;; *) die "$base is x86_64 but no x86_64 disk image is being uploaded" ;; esac
        ;;
    esac
    FEED_ARTIFACT_PUTS+=("releases/$VERSION/$base|$f|application/octet-stream")
  done
  FEED_POINTER_PUTS+=("appcast.xml|$FEED_DIR/appcast.xml|application/xml; charset=utf-8")
  if [ -f "$FEED_DIR/notes/$VERSION.html" ]; then
    FEED_POINTER_PUTS+=("notes/$VERSION.html|$FEED_DIR/notes/$VERSION.html|text/html; charset=utf-8")
  fi
  FEED_POINTER_PUTS+=("beta.json|$FEED_DIR/beta.json|application/json; charset=utf-8")
  echo "beta-upload.sh: feed staging passed for $VERSION (${#FEED_ARTIFACT_PUTS[@]} artifact(s), appcast + manifest)"
fi

# The generated SHA256SUMS, staged under target/ (never in the tree).
stage="target/beta-host/$VERSION"
mkdir -p "$stage"
printf '%s\n' "${SUM_LINES[@]}" >"$stage/SHA256SUMS"  # nonempty-array

puts=()
for file in "${UPLOADS[@]}"; do  # nonempty-array
  base=${file##*/}
  puts+=("releases/$VERSION/$base|$file|application/octet-stream")
done
for row in ${FEED_ARTIFACT_PUTS[@]+"${FEED_ARTIFACT_PUTS[@]}"}; do puts+=("$row"); done
puts+=("tester-guide.md|$GUIDE|text/markdown; charset=utf-8")
puts+=("SHA256SUMS|$stage/SHA256SUMS|text/plain; charset=utf-8")
for row in ${FEED_POINTER_PUTS[@]+"${FEED_POINTER_PUTS[@]}"}; do puts+=("$row"); done
puts+=("install.sh|$INSTALLER|text/plain; charset=utf-8")

printf 'Delupad beta upload plan\n'
printf '  bucket:   %s (served at %s once the owner deploys the Worker route; the object keys below carry no prefix)\n' "$BUCKET" "$BETA_BASE_URL"
printf '  version:  %s\n' "$VERSION"
printf '  mode:     %s\n' "$([ "$GO" = 1 ] && echo UPLOAD || echo 'DRY RUN (nothing is uploaded; pass --go to upload)')"
for row in "${puts[@]}"; do  # nonempty-array
  key=${row%%|*}
  rest=${row#*|}
  src=${rest%%|*}
  ctype=${rest#*|}
  printf '  put      cf r2 objects put %s --bucket-name %s --file=%s --content-type=%s\n' "$key" "$BUCKET" "$src" "$ctype"
done
printf '  sums file:\n'
printf '    %s\n' "${SUM_LINES[@]}"  # nonempty-array
print_cache_note

if [ "$GO" = 0 ]; then
  echo "dry run: nothing was uploaded."
  exit 0
fi

command -v cf >/dev/null 2>&1 || die "cf CLI not found on PATH; this script uploads through the signed-in cf CLI (see docs/beta/hosting.md)"
CFARGS=()
if [ -n "${DELU_BETA_CF_PROFILE:-}" ]; then
  CFARGS=(--profile "$DELU_BETA_CF_PROFILE")
fi

for row in "${puts[@]}"; do  # nonempty-array
  key=${row%%|*}
  rest=${row#*|}
  src=${rest%%|*}
  ctype=${rest#*|}
  size=$(wc -c <"$src" | tr -d ' ')
  cf ${CFARGS[@]+"${CFARGS[@]}"} r2 objects put "$key" --bucket-name "$BUCKET" --file="$src" --content-type="$ctype" --content-length="$size"
done
printf 'Uploaded %s to %s; testers install with: %s\n' "$VERSION" "$BUCKET" "$BETA_INSTALL_CMD"
print_cache_note
