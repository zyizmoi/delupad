#!/usr/bin/env bash
# Upload a closed-beta macOS disk image set to the R2 bucket behind
# beta.example.com (docs/beta/hosting.md). Preparation only until the
# owner says go: with no flag the script is a dry run and prints the plan.
#
#   scripts/beta-upload.sh <unsigned-macos.dmg> [more unsigned .dmg files]
#   scripts/beta-upload.sh --go <unsigned-macos.dmg> [...]
#
# Each disk image must be a beta package from scripts/beta-mac.sh (or
# scripts/release.sh with SIGNING_IDENTITY=- and DELU_APP_FEATURES=beta):
# delu-pad-<version>+<stamp>-macos-<arch>-unsigned.dmg, at most one per
# arch, and its .sha256 sidecar (written by release.sh) must still match.
# Every image must also be a numbered beta version (0.2.0-beta.1) and pass
# the key scan below (xtask guard no-dev-keys plus oc_sk_/sk- patterns on the
# mounted app binaries); the script refuses before uploading anything when
# either check fails, in dry-run mode too.
#
# Uploads, in this order, with the repo-local pinned Wrangler only
# (platforms/beta-host/node_modules, or the delu-sync-server copy; never a
# global wrangler):
#   1. releases/<version>/<dmg>            (immutable, cached for a year)
#   2. tester-guide.md                     (docs/beta/tester-guide.md)
#   3. SHA256SUMS                          (current set, <sha>  <key> lines)
#   4. install.sh                          (platforms/beta-host/install.sh)
# SHA256SUMS and install.sh go last, so a tester can never be pointed at
# a disk image that is not uploaded yet. No secret is printed or stored
# by this script: Wrangler uses its own login session (see hosting.md).
set -euo pipefail
export PATH="$HOME/.cargo/bin:$PATH"
cd "$(dirname "${BASH_SOURCE[0]}")/.."

BUCKET=${DELU_BETA_BUCKET:-delupad-beta}
CONFIG=platforms/beta-host/wrangler.jsonc
GUIDE=docs/beta/tester-guide.md
INSTALLER=platforms/beta-host/install.sh
GO=0
DMGS=()

die() { echo "beta-upload.sh: $*" >&2; exit 1; }

for arg in "$@"; do
  case $arg in
    --go) GO=1 ;;
    --dry-run) GO=0 ;;
    -h | --help | help)
      sed -n '2,/^set -euo pipefail$/p' "${BASH_SOURCE[0]}" | sed '$d' | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    -*) die "unknown option '$arg' (options: --go, --dry-run)" ;;
    *) DMGS+=("$arg") ;;
  esac
done
[ ${#DMGS[@]} -gt 0 ] || die "give at least one beta .dmg (unsigned, macos-arm64 or macos-x86_64); nothing was uploaded"
[ -f "$GUIDE" ] || die "$GUIDE is missing"
[ -f "$INSTALLER" ] || die "$INSTALLER is missing"
[ -f "$CONFIG" ] || die "$CONFIG is missing"

version_of() {
  # delu-pad-<version>+<build time>... -> <version>
  local base=${1##*/}
  base=${base#delu-pad-}
  printf '%s' "${base%%+*}"
}

# Scan one disk image for a baked-in owner key before it can be uploaded:
# mount it read-only and run the release guard (no dev-key reader, no baked
# personal key, no dev-proxy entries) on both shipped binaries, plus a raw
# search for oc_sk_ tokens and credential-shaped sk- tokens (a boundary,
# then at least 20 alphanumerics, so CSS-token lookalikes inside ordinary
# strings do not match). Returns non-zero when the scan fails.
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
    scripts/xtask.sh guard no-dev-keys --no-build "$bin" >/dev/null || rc=1
    if LC_ALL=C grep -a -q 'oc_sk_' "$bin"; then
      echo "beta-upload.sh: oc_sk_ key pattern found in ${bin##*/} inside ${dmg##*/}" >&2
      rc=1
    fi
    if LC_ALL=C grep -a -E -q '(^|[^A-Za-z0-9_-])sk-[A-Za-z0-9]{20,}([^A-Za-z0-9_-]|$)' "$bin"; then
      echo "beta-upload.sh: credential-shaped sk- pattern found in ${bin##*/} inside ${dmg##*/}" >&2
      rc=1
    fi
  done
  hdiutil detach "$mount" >/dev/null 2>&1 || true
  rmdir "$mount" 2>/dev/null || rm -rf "$mount"
  return $rc
}

VERSION=""
ARCHES=""
SUM_LINES=()
for dmg in "${DMGS[@]}"; do  # nonempty-array
  [ -f "$dmg" ] || die "$dmg does not exist"
  base=${dmg##*/}
  case $base in
    delu-pad-*-macos-arm64-unsigned.dmg) arch=arm64 ;;
    delu-pad-*-macos-x86_64-unsigned.dmg) arch=x86_64 ;;
    *) die "$base is not a beta macOS disk image (want delu-pad-<version>+<stamp>-macos-arm64|x86_64-unsigned.dmg)" ;;
  esac
  case " $ARCHES " in
    *" $arch "*) die "two disk images for $arch; give at most one per arch" ;;
  esac
  ARCHES="$ARCHES $arch"
  v=$(version_of "$base")
  [ -n "$VERSION" ] || VERSION=$v
  [ "$v" = "$VERSION" ] || die "disk images disagree on version ($VERSION vs $v); upload one version at a time"
  sum=$(shasum -a 256 "$dmg" | awk '{print $1}')
  if [ -f "$dmg.sha256" ]; then
    sidecar=$(awk '{print $1}' "$dmg.sha256")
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

# Key scan every image before anything is uploaded, dry-run included: mount
# each disk image and scan the shipped binaries for a baked-in owner key.
[ -x "${CARGO_TARGET_DIR:-target}/debug/xtask" ] || cargo build -p xtask --locked >/dev/null
for dmg in "${DMGS[@]}"; do  # nonempty-array
  scan_dmg "$dmg" || die "key scan failed for ${dmg##*/}; refusing to upload it"
  echo "beta-upload.sh: key scan passed for ${dmg##*/}"
done

# The generated SHA256SUMS, staged under target/ (never in the tree).
stage="target/beta-host/$VERSION"
mkdir -p "$stage"
printf '%s\n' "${SUM_LINES[@]}" >"$stage/SHA256SUMS"  # nonempty-array

puts=()
for dmg in "${DMGS[@]}"; do  # nonempty-array
  base=${dmg##*/}
  puts+=("releases/$VERSION/$base|$dmg|application/octet-stream|public, max-age=31536000, immutable")
done
puts+=("tester-guide.md|$GUIDE|text/markdown; charset=utf-8|public, max-age=3600")
puts+=("SHA256SUMS|$stage/SHA256SUMS|text/plain; charset=utf-8|public, max-age=60")
puts+=("install.sh|$INSTALLER|text/plain; charset=utf-8|public, max-age=60")

printf 'Delupad beta upload plan\n'
printf '  bucket:   %s (served at beta.example.com once the owner attaches the domain)\n' "$BUCKET"
printf '  version:  %s\n' "$VERSION"
printf '  mode:     %s\n' "$([ "$GO" = 1 ] && echo UPLOAD || echo 'DRY RUN (nothing is uploaded; pass --go to upload)')"
for row in "${puts[@]}"; do  # nonempty-array
  key=${row%%|*}
  rest=${row#*|}
  src=${rest%%|*}
  printf '  put      %s/%s  <-  %s\n' "$BUCKET" "$key" "$src"
done
printf '  sums file:\n'
printf '    %s\n' "${SUM_LINES[@]}"  # nonempty-array

if [ "$GO" = 0 ]; then
  echo "dry run: nothing was uploaded."
  exit 0
fi

# Repo-local Wrangler only: this folder's install, else the delu-sync-server
# copy pinned in the same repo. Never a wrangler from PATH.
WRANGLER=""
for cand in platforms/beta-host/node_modules/.bin/wrangler crates/delu-sync-server/node_modules/.bin/wrangler; do
  if [ -x "$cand" ]; then WRANGLER=$cand; break; fi
done
[ -n "$WRANGLER" ] || die "no repo-local wrangler found; install it once with: (cd platforms/beta-host && npm install)  -- see docs/beta/hosting.md"

for row in "${puts[@]}"; do  # nonempty-array
  key=${row%%|*}
  rest=${row#*|}
  src=${rest%%|*}
  rest=${rest#*|}
  ctype=${rest%%|*}
  cache=${rest#*|}
  "$WRANGLER" --config "$CONFIG" r2 object put "$BUCKET/$key" --file="$src" --content-type="$ctype" --cache-control="$cache"
done
printf 'Uploaded %s to %s; testers install with: curl -fsSL https://beta.example.com/install.sh | sh\n' "$VERSION" "$BUCKET"
