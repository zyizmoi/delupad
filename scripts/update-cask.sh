#!/usr/bin/env bash
# Point a Delupad Homebrew cask at a new release: rewrite its `version` stanza and the two
# standalone `sha256` lines (arm64 first, then x86_64) from the .dmg artefacts of a tagged
# build. At a release tag `scripts/version.sh artifact macos --format dmg` names them
# `delu-pad-<version>-macos-<arch>.dmg`. Manual step, never automatic
# (docs/spec/VERSIONING.md section 9.2): this script publishes nothing. A real run downloads
# the two artefacts only to hash them; committing the tap change stays the owner's.
#
#   scripts/update-cask.sh <version> [--dry-run] [cask-file]
#
# <version> is strict SemVer 2.0.0 (https://semver.org): a numeric core with no leading
# zeros and an optional pre-release (`0.2.0-beta.1`, `0.2.0-rc.1`, `0.2.0-nightly.20261204`).
# Build metadata (`+...`) is refused: it belongs to a build stamp, never a cask version.
#
# A beta gets its own cask rather than moving the stable one. Homebrew convention is a
# separate cask whose token carries an `@beta` suffix: the token reference in
# https://docs.brew.sh/Cask-Cookbook allows `@` suffixes, and
# https://formulae.brew.sh/cask/firefox@beta is the standing example. The full pre-release
# still goes in the version stanza (`version "0.2.0-beta.1"`). So a `-beta` version defaults
# to `delupad@beta.rb` and every other version to `delupad.rb`; an explicit cask-file
# argument always wins. The cask file lives in the tap, not this repo, and a relative path
# is taken from the repo root.
#
# DELU_RELEASE_BASE_URL names Delupad's own release location (a trailing slash is fine):
# artefacts are fetched from `$DELU_RELEASE_BASE_URL/delu-pad-<version>-macos-<arch>.dmg`.
# It is deliberately not a literal in this repo; a real run refuses to start without it.
# `--dry-run` needs no URL and no network: it prints the artefact URLs and the changed
# stanza lines (with placeholder hashes) and writes nothing.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

die() { echo "update-cask.sh: $*" >&2; exit 1; }
usage() { echo "usage: scripts/update-cask.sh <version> [--dry-run] [cask-file]" >&2; }

version='' cask_file='' dry_run=0
for arg in "$@"; do
  case $arg in
    --dry-run) dry_run=1 ;;
    -h | --help) usage; exit 0 ;;
    --*) die "unknown option '$arg' (only --dry-run)"; usage ;;
    *)
      if [ -z "$version" ]; then version=$arg
      elif [ -z "$cask_file" ]; then cask_file=$arg
      else die "unexpected extra argument '$arg'"; usage; fi ;;
  esac
done
[ -n "$version" ] || { usage; die "a version is required, for example 0.2.0-beta.1"; }

# Strict SemVer: numeric core, no leading zeros, optional pre-release, no build metadata.
case $version in
  *+*) die "'$version' has build metadata; a cask version is X.Y.Z[-pre-release] with no '+...'" ;;
  v*) die "'$version' starts with 'v'; a cask version has no 'v' prefix" ;;
  *.) die "'$version' ends with a dot; it is not SemVer" ;;
esac
core=$version pre=''
case $version in
  *-*) core=${version%%-*} pre=${version#*-} ;;
esac
IFS=. read -r c1 c2 c3 c4 <<< "$core"
[ -z "${c4:-}" ] || die "'$version' is not SemVer: the core has more than three numbers"
for part in "$c1" "$c2" "$c3"; do
  [[ $part =~ ^(0|[1-9][0-9]*)$ ]] || die "'$version' is not SemVer: core part '$part' is not a number without a leading zero"
done
channel=''
if [ -n "$pre" ] || [ "$core" != "$version" ]; then
  [ -n "$pre" ] || die "'$version' has an empty pre-release"
  case $pre in
    *.) die "'$version' ends with a dot; it is not SemVer" ;;
  esac
  rest=$pre
  while [ -n "$rest" ]; do
    case $rest in
      *.*) part=${rest%%.*}; rest=${rest#*.} ;;
      *) part=$rest; rest='' ;;
    esac
    [ -n "$channel" ] || channel=$part
    [[ $part =~ ^[0-9A-Za-z-]+$ ]] || die "'$version' is not SemVer: pre-release part '$part' is empty or has a bad character"
    case $part in
      *[!0-9]*) ;;
      *) [[ $part =~ ^(0|[1-9][0-9]*)$ ]] || die "'$version' is not SemVer: numeric pre-release part '$part' has a leading zero" ;;
    esac
  done
fi

# A beta defaults to its own `@beta` cask (see the header); anything else to `delupad.rb`.
if [ -z "$cask_file" ]; then
  case $channel in
    beta) cask_file=delupad@beta.rb ;;
    *) cask_file=delupad.rb ;;
  esac
fi

base=${DELU_RELEASE_BASE_URL:-}
while [ "${base%/}" != "$base" ]; do base=${base%/}; done
arm_name="delu-pad-$version-macos-arm64.dmg"
intel_name="delu-pad-$version-macos-x86_64.dmg"
zero64=0000000000000000000000000000000000000000000000000000000000000000000000
arm_hash=$zero64 intel_hash=$zero64
workdir=$(mktemp -d)
trap 'rm -rf "$workdir"' EXIT

# Rewrite the first version line and the standalone sha256 lines (arm64, then x86_64),
# in that order. Anything else is left byte for byte.
transform() {
  local seen_version=0 sha_seen=0 line part_hash
  : > "$2"
  while IFS= read -r line || [ -n "$line" ]; do
    if [ "$seen_version" -eq 0 ] && [[ $line =~ ^([[:space:]]*version[[:space:]]+)\"[^\"]*\"(.*)$ ]]; then
      printf '%s"%s"%s\n' "${BASH_REMATCH[1]}" "$version" "${BASH_REMATCH[2]}" >> "$2"
      seen_version=1
    elif [[ $line =~ ^([[:space:]]*sha256[[:space:]]+)\"[^\"]*\"(.*)$ ]]; then
      sha_seen=$((sha_seen + 1))
      case $sha_seen in
        1) part_hash=$arm_hash ;;
        2) part_hash=$intel_hash ;;
        *) die "$1: more than two sha256 lines (arm64, then x86_64, are expected)" ;;
      esac
      printf '%s"%s"%s\n' "${BASH_REMATCH[1]}" "$part_hash" "${BASH_REMATCH[2]}" >> "$2"
    else
      printf '%s\n' "$line" >> "$2"
    fi
  done < "$1"
  [ "$seen_version" -eq 1 ] || die "$1: no version stanza found"
  [ "$sha_seen" -eq 2 ] || die "$1: expected two standalone sha256 lines (arm64, then x86_64), found $sha_seen"
}

display_base=${base:-'<DELU_RELEASE_BASE_URL>'}
echo "version:  $version${channel:+ (channel: $channel)}"
echo "cask:     $cask_file"
echo "arm64:    $display_base/$arm_name"
echo "x86_64:   $display_base/$intel_name"

if [ "$dry_run" -eq 1 ]; then
  if [ -f "$cask_file" ]; then
    transform "$cask_file" "$workdir/out.rb"
    diff -u "$cask_file" "$workdir/out.rb" || true
  else
    echo "$cask_file does not exist; a real run stops there (create the tap cask first)."
    printf '  version "%s"\n  sha256 "%s"  # arm64\n  sha256 "%s"  # x86_64\n' "$version" "$arm_hash" "$intel_hash"
  fi
  echo "dry run: nothing downloaded, nothing written"
  exit 0
fi

[ -n "$base" ] || die "DELU_RELEASE_BASE_URL is not set; name Delupad's release location in it (no download URL is committed to this repo)"
[ -f "$cask_file" ] || die "$cask_file does not exist; create the tap cask first, or pass its path"
curl -fsSL --retry 3 -o "$workdir/$arm_name" "$base/$arm_name"
curl -fsSL --retry 3 -o "$workdir/$intel_name" "$base/$intel_name"
arm_hash=$(shasum -a 256 "$workdir/$arm_name" | awk '{print $1}')
intel_hash=$(shasum -a 256 "$workdir/$intel_name" | awk '{print $1}')
transform "$cask_file" "$workdir/out.rb"
cat "$workdir/out.rb" > "$cask_file"
echo "updated $cask_file to $version (arm64 $arm_hash, x86_64 $intel_hash); commit it in the tap when ready"
