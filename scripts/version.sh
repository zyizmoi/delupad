#!/usr/bin/env bash
# One version for the whole repo. The root Cargo.toml [workspace.package].version is the source;
# everything else is derived from it or checked against it (docs/VERSIONING.md, section 3).
#
#   scripts/version.sh                  show the version and every value derived from it
#   scripts/version.sh print            the version, e.g. 0.1.0 or 0.2.0-beta.1
#   scripts/version.sh core             X.Y.Z without any pre-release part
#   scripts/version.sh android-code [V] the Android versionCode (and macOS CFBundleVersion) of V (default: the version)
#   scripts/version.sh set X.Y.Z[-beta.N]   rewrite every copy of the version, then run check
#   scripts/version.sh check            fail if any copy differs from the source (the CI drift check)
#   scripts/version.sh nightly [--date YYYYMMDD] [--sha SHA] [--run N]
#                                       print the nightly version, e.g. 0.1.0-nightly.20261204+3f2a1bc
#   scripts/version.sh nightly-env [same options]
#                                       print DELU_PRERELEASE=, DELU_BUILD_ID=, DELU_ANDROID_CODE= and
#                                       DELU_NIGHTLY_VERSION= lines (append them to $GITHUB_ENV, or eval them)
#   scripts/version.sh gradle-args [V]  the -P arguments scripts/android-build.sh gives Gradle
#
# Android versionCode (monotonic, equal to SemVer order, under Google Play's 2,100,000,000 cap):
#   code = major * 100_000_000 + minor * 100_000 + patch * 100 + slot
#   slot = 99 for a stable release, N (1 to 98) for X.Y.Z-beta.N
# Nightly builds are a separate app (app.delu.pad.nightly), so they have a code space of their own:
#   nightly code = (YYYYMMDD - 20000000) * 100 + run, where run is the quarter hour of the UTC day (0 to 95),
#   so a later nightly always has the larger code (two builds in one quarter hour share one; --run overrides, 0 to 99)
# No git call runs at build time; only the nightly command asks git (for the last tag and the commit).
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
cd "$root"

# Every file that holds a literal copy of the version, besides the source and the lock files.
# The first line starting with version = " is the [package] version.
FIRST_FILES=(
  app/Cargo.toml
  app/crates/core/Cargo.toml
  app/crates/cli/Cargo.toml
  crates/delu-llm/web-test/Cargo.toml
)
LOCK_FILES=(Cargo.lock app/Cargo.lock crates/delu-llm/web-test/Cargo.lock)
ISS=app/packaging/windows/quiet-md.iss
GRADLE=app/android/app/build.gradle.kts
APP_CRATES=(fdl_core quiet_cli quiet_md)

die() { echo "version.sh: $*" >&2; exit 1; }

SEMVER_RE='^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-(beta)\.([1-9][0-9]*))?$'

# The source of truth: [workspace.package] version in the root Cargo.toml.
source_version() {
  awk '/^\[/ { in_pkg = ($0 == "[workspace.package]") } in_pkg && /^version = "/ { gsub(/^version = "|"$/, ""); print; exit }' Cargo.toml
}

core_of() { echo "${1%%-*}"; }

# Checks that $1 is a version a release can take; leaves the parts in BASH_REMATCH.
validate() {
  [[ $1 =~ $SEMVER_RE ]] || die "'$1' is not X.Y.Z or X.Y.Z-beta.N (the forms a release can take)"
  local major=${BASH_REMATCH[1]} minor=${BASH_REMATCH[2]} patch=${BASH_REMATCH[3]} n=${BASH_REMATCH[6]:-}
  (( major <= 20 )) || die "major $major is over 20: the Android versionCode would pass 2,100,000,000"
  (( minor <= 999 && patch <= 999 )) || die "minor and patch must be 999 or less (versionCode has three digits each)"
  if [[ -n $n ]]; then (( n <= 98 )) || die "beta.$n: the slot holds beta.1 to beta.98"; fi
  return 0
}

android_code() {
  validate "$1"
  local major=${BASH_REMATCH[1]} minor=${BASH_REMATCH[2]} patch=${BASH_REMATCH[3]} slot=${BASH_REMATCH[6]:-99}
  echo $(( major * 100000000 + minor * 100000 + patch * 100 + slot ))
}

# Reads --date, --sha and --run into NIGHTLY_DATE, NIGHTLY_SHA and NIGHTLY_RUN.
nightly_args() {
  NIGHTLY_DATE=$(date -u +%Y%m%d); NIGHTLY_SHA=
  # the quarter hour of the UTC day (0 to 95): a later nightly the same day has a larger code
  NIGHTLY_RUN=$(( (10#$(date -u +%H) * 60 + 10#$(date -u +%M)) / 15 ))
  while (( $# )); do
    case $1 in
      --date) NIGHTLY_DATE=${2:?--date needs a value}; shift 2 ;;
      --sha) NIGHTLY_SHA=${2:?--sha needs a value}; shift 2 ;;
      --run) NIGHTLY_RUN=${2:?--run needs a value}; shift 2 ;;
      *) die "unknown option $1" ;;
    esac
  done
  [[ $NIGHTLY_DATE =~ ^20[0-9]{6}$ ]] || die "--date must be YYYYMMDD, got '$NIGHTLY_DATE'"
  { [[ $NIGHTLY_RUN =~ ^[0-9]+$ ]] && (( NIGHTLY_RUN <= 99 )); } || die "--run must be 0 to 99, got '$NIGHTLY_RUN'"
  if [[ -z $NIGHTLY_SHA ]]; then NIGHTLY_SHA=$(git rev-parse --short=7 HEAD 2>/dev/null || true); fi
  [[ $NIGHTLY_SHA =~ ^[0-9a-f]{7,40}$ ]] || die "no commit id: pass --sha"
  NIGHTLY_SHA=${NIGHTLY_SHA:0:7}
}

# The version a nightly leads up to: the source version while it is unreleased, else the next patch.
# (A nightly must sort above the last stable and below the coming release.) A beta source is used as it is.
nightly_base() {
  local v core a b c
  v=$(source_version); core=$(core_of "$v")
  if [[ $v == "$core" ]] && git rev-parse -q --verify "refs/tags/v$v" >/dev/null 2>&1; then
    IFS=. read -r a b c <<<"$core"
    echo "$a.$b.$((c + 1))"
  else
    echo "$core"
  fi
}

nightly_code() { echo $(( (NIGHTLY_DATE - 20000000) * 100 + NIGHTLY_RUN )); }

# --- set and check -------------------------------------------------------------------------------

# Replaces the first version = "..." line of $1.
set_first() {
  local f=$1 v=$2 tmp
  tmp=$(mktemp)
  awk -v v="$v" '!done && /^version = "/ { print "version = \"" v "\""; done = 1; next } { print }' "$f" >"$tmp"
  cat "$tmp" >"$f"; rm -f "$tmp"
}

first_of() { awk '/^version = "/ { gsub(/^version = "|"$/, ""); print; exit }' "$1"; }

# Names of the packages whose version follows ours: the root crates, the web test crate and the app crates.
ours() {
  local f
  for f in crates/*/Cargo.toml crates/delu-llm/web-test/Cargo.toml; do
    awk '/^name = "/ { gsub(/^name = "|"$/, ""); print; exit }' "$f"
  done
  printf '%s\n' "${APP_CRATES[@]}"
}

# Lock files: each [[package]] block of ours (the ones with no source line) carries the version.
# Mode "set" prints the file with those blocks rewritten; mode "list" prints name TAB version for them.
lock_pass() {
  local mode=$1 file=$2 v=${3:-}
  awk -v mode="$mode" -v want="$v" -v names="$(ours | paste -sd, -)" '
    BEGIN { n = split(names, a, ","); for (i = 1; i <= n; i++) mine[a[i]] = 1 }
    function flush(   i, name, has_source, vline, cur) {
      name = ""; has_source = 0; vline = 0
      for (i = 1; i <= len; i++) {
        if (buf[i] ~ /^name = "/) { name = buf[i]; sub(/^name = "/, "", name); sub(/"$/, "", name) }
        if (buf[i] ~ /^source = /) has_source = 1
        if (buf[i] ~ /^version = "/) vline = i
      }
      if (name in mine && !has_source && vline) {
        if (mode == "set") buf[vline] = "version = \"" want "\""
        else { cur = buf[vline]; sub(/^version = "/, "", cur); sub(/"$/, "", cur); print name "\t" cur }
      }
      if (mode == "set") for (i = 1; i <= len; i++) print buf[i]
      len = 0
    }
    /^\[\[package\]\]/ { flush(); buf[++len] = $0; inpkg = 1; next }
    /^$/ { if (inpkg) { flush(); inpkg = 0 } if (mode == "set") print ""; next }
    { if (inpkg) buf[++len] = $0; else if (mode == "set") print }
    END { flush() }
  ' "$file"
}

set_lock() {
  local f=$1 v=$2 tmp
  [[ -f $f ]] || return 0
  tmp=$(mktemp)
  lock_pass set "$f" "$v" >"$tmp"
  cat "$tmp" >"$f"; rm -f "$tmp"
}

do_set() {
  local v=$1 f tmp
  validate "$v"
  tmp=$(mktemp)
  awk -v v="$v" '/^\[/ { in_pkg = ($0 == "[workspace.package]") } in_pkg && !done && /^version = "/ { print "version = \"" v "\""; done = 1; next } { print }' Cargo.toml >"$tmp"
  cat "$tmp" >Cargo.toml; rm -f "$tmp"
  for f in "${FIRST_FILES[@]}"; do set_first "$f" "$v"; done
  for f in "${LOCK_FILES[@]}"; do set_lock "$f" "$v"; done
  if [[ -f $ISS ]]; then
    tmp=$(mktemp)
    sed -E 's|^([[:space:]]*#define AppVersion ")[^"]*(")|\1'"$v"'\2|' "$ISS" >"$tmp"; cat "$tmp" >"$ISS"; rm -f "$tmp"
  fi
  echo "version set to $v (Android versionCode $(android_code "$v"))"
  do_check
}

do_check() {
  local v f bad=0 name ver
  v=$(source_version)
  [[ -n $v ]] || die "no version in the [workspace.package] table of Cargo.toml"
  validate "$v"
  drift() { echo "drift: $1 has $2, the source (Cargo.toml) has $v" >&2; bad=1; }
  for f in "${FIRST_FILES[@]}"; do
    [[ $(first_of "$f") == "$v" ]] || drift "$f" "$(first_of "$f")"
  done
  # the workspace crates must inherit the version rather than type it
  for f in crates/*/Cargo.toml; do
    grep -q '^version.workspace = true' "$f" || { echo "drift: $f does not use version.workspace = true" >&2; bad=1; }
  done
  for f in "${LOCK_FILES[@]}"; do
    [[ -f $f ]] || continue
    while IFS=$'\t' read -r name ver; do
      [[ $ver == "$v" ]] || drift "$f ($name)" "$ver"
    done < <(lock_pass list "$f")
  done
  if [[ -f $ISS ]] && ! grep -Eq "^[[:space:]]*#define AppVersion \"$v\"" "$ISS"; then drift "$ISS" "$(grep -Eo '#define AppVersion "[^"]*"' "$ISS")"; fi
  # Android: Gradle takes the version from -P properties; a typed literal would be a second source.
  if grep -Eq '^[[:space:]]*version(Name|Code)[[:space:]]*=[[:space:]]*("|[0-9])' "$GRADLE"; then
    echo "drift: $GRADLE types a versionName or versionCode; it must read -PdeluVersionName and -PdeluVersionCode" >&2; bad=1
  fi
  if ! { grep -q 'deluVersionName' "$GRADLE" && grep -q 'deluVersionCode' "$GRADLE"; }; then
    echo "drift: $GRADLE does not read deluVersionName and deluVersionCode" >&2; bad=1
  fi
  grep -q 'version.sh' scripts/android-build.sh || { echo "drift: scripts/android-build.sh does not take the Android version from scripts/version.sh" >&2; bad=1; }
  # macOS: the bundle script derives both plist values.
  grep -q 'version.sh' scripts/mac-app.sh || { echo "drift: scripts/mac-app.sh does not take the bundle version from scripts/version.sh" >&2; bad=1; }
  (( bad == 0 )) || die "version drift found (fix with: scripts/version.sh set $v)"
  echo "version $v: no drift (${#FIRST_FILES[@]} manifests, ${#LOCK_FILES[@]} lock files, the Windows installer, Gradle and the bundle scripts)"
}

do_show() {
  local v; v=$(source_version)
  validate "$v"
  printf '%-22s %s\n' "version" "$v"
  printf '%-22s %s\n' "core" "$(core_of "$v")"
  printf '%-22s %s\n' "android versionName" "$v"
  printf '%-22s %s\n' "android versionCode" "$(android_code "$v")"
  printf '%-22s %s\n' "macOS short version" "$(core_of "$v")"
  printf '%-22s %s\n' "macOS CFBundleVersion" "$(android_code "$v")"
}

cmd=${1:-show}
shift || true
case $cmd in
  show) do_show ;;
  print) source_version ;;
  core) core_of "$(source_version)" ;;
  android-code) android_code "${1:-$(source_version)}" ;;
  gradle-args) v=${1:-$(source_version)}; echo "-PdeluVersionName=$v -PdeluVersionCode=$(android_code "$v")" ;;
  set) [[ $# -eq 1 ]] || die "usage: version.sh set X.Y.Z[-beta.N]"; do_set "$1" ;;
  check) do_check ;;
  nightly) nightly_args "$@"; echo "$(nightly_base)-nightly.$NIGHTLY_DATE+$NIGHTLY_SHA" ;;
  nightly-env)
    nightly_args "$@"
    echo "DELU_PRERELEASE=nightly.$NIGHTLY_DATE"
    echo "DELU_BUILD_ID=$NIGHTLY_SHA"
    echo "DELU_ANDROID_CODE=$(nightly_code)"
    echo "DELU_NIGHTLY_VERSION=$(nightly_base)-nightly.$NIGHTLY_DATE+$NIGHTLY_SHA"
    ;;
  -h|--help|help) sed -n '2,22p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//' ;;
  *) die "unknown command '$cmd' (try: scripts/version.sh help)" ;;
esac
