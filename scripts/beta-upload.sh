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
