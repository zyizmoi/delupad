#!/usr/bin/env bash
# One version for the whole repo. The root Cargo.toml [workspace.package].version is the source;
# everything else is derived from it or checked against it (docs/spec/VERSIONING.md, section 3).
#
#   scripts/version.sh                  show the version and every value derived from it
#   scripts/version.sh print            the version, e.g. 0.1.0 or 0.2.0-beta.1
#   scripts/version.sh core             X.Y.Z without any pre-release part
#   scripts/version.sh stamp            the build stamp every artefact name and bundle carries:
#                                       0.1.0+20261207T0412Z.befd573, with -dirty on a changed tree, and
#                                       0.1.0+20261207T0412Z for a clean checkout at the tag v0.1.0 (a
#                                       release): the version, the UTC build time and the commit
#   scripts/version.sh build-time       the UTC build time of the stamp: 20261207T0412Z
#   scripts/version.sh build-id         the commit of the stamp, with -dirty; empty at a release tag
#   scripts/version.sh build-number     the Android versionCode and macOS CFBundleVersion
#   scripts/version.sh artifact KIND [options]
#                                       the file name of a build output, without its directory:
#                                       apk --abi arm64|x86_64 --variant debug|release [--personal] [--unsigned]
#                                       aab --abi ...
#                                       linux --format tar|appimage|flatpak [--arch arm64|x86_64] [--profile test] [--personal]
#                                       macos --arch arm64|x86_64 --format zip|dmg|dsym [--unsigned]
#                                       alias --format apk|aab --variant debug|release [--personal] [--unsigned]
#   scripts/version.sh validate V       refuse a version a release cannot take
#   scripts/version.sh set X.Y.Z[-alpha.N|-beta.N]   rewrite every copy of the version, then run check
#   scripts/version.sh owner-next [--alpha|--beta]
#                                       the next owner-release version on a channel (alpha by
#                                       default): the next minor's next numbered pre-release,
#                                       computed from the v* tags (0.2.0-alpha.1)
#                                       (scripts/release-internal.sh, docs/development/versioning.md)
#   scripts/version.sh check            fail if any copy differs from the source (cargo xtask guard version, the CI drift check)
#   scripts/version.sh nightly [--date YYYYMMDD] [--sha SHA] [--run N]
#                                       print the nightly version, e.g. 0.1.0-nightly.20261204+20261207T0412Z.3f2a1bc
#   scripts/version.sh nightly-env [same options]
#                                       print DELU_PRERELEASE=, DELU_BUILD_ID=, DELU_BUILD_TIME=,
#                                       DELU_BUILD_NUMBER=, DELU_STAMP= and DELU_NIGHTLY_VERSION= lines
#                                       (eval them once, as cicd/nightly.yaml does)
#   scripts/version.sh gradle-args      the -P arguments scripts/android-build.sh gives Gradle
#
# Build stamp: the version, the UTC build time and the commit, one string for every artefact name and
# every bundle's metadata (docs/development/versioning.md):
#   <version>+<YYYYMMDD>T<HHMM>Z[.<sha7>[-dirty]]
# A clean checkout at the tag v<version> is a release: no commit and no -dirty, but the time stays, so
# two release builds of one tag are still told apart. The time is taken once per build: the time in
# DELU_STAMP when a caller names the whole stamp (the Linux container gets it from the host), else
# DELU_BUILD_TIME, else SOURCE_DATE_EPOCH, else this host's UTC clock. Export DELU_STAMP once a build
# has taken it, so every artefact and every later version.sh call carry the same stamp. DELU_STAMP,
# DELU_BUILD_ID and DELU_BUILD_NUMBER name the build instead of the git state when they are set: the
# Linux container builds from a bind-mounted checkout it does not own, so scripts/linux-personal.sh
# passes them in.
#
# Android versionCode (strictly increasing, under Google Play's 2,100,000,000 cap):
#   code = 1_010_000 + git rev-list --count HEAD (the build number, also the macOS CFBundleVersion)
# The base is above every code ever shipped: 0.1.0 was 100099 (the retired version-derived scheme) and
# 0.2.0-beta.3 was 1004117 (this scheme with a base of 1_000_000, before the history was shortened).
# Android refuses a lower code as a downgrade. A history rewrite that drops commits needs a higher base. The commit count on top only grows, whatever the
# version does. No git history is an error: pass DELU_BUILD_NUMBER (the Linux container gets it from
# the host).
# Nightly builds are a separate app (app.delu.pad.nightly), so they have a code space of their own:
#   nightly code = (YYYYMMDD - 20000000) * 100 + run, where run is the quarter hour of the UTC day (0 to 95),
#   so a later nightly always has the larger code (two builds in one quarter hour share one; --run overrides, 0 to 99)
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
cd "$root"

# Every file that holds a literal copy of the version, besides the source and the lock files. The
# workspace crates inherit it (version.workspace = true); only the web test crate, its own workspace,
# types it. The first line starting with version = " is the [package] version.
FIRST_FILES=(
  crates/delu-llm/web-test/Cargo.toml
)
LOCK_FILES=(Cargo.lock crates/delu-llm/web-test/Cargo.lock)
ISS=platforms/windows/delu-pad.iss

die() { echo "version.sh: $*" >&2; exit 1; }

SEMVER_RE='^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-(alpha|beta)\.([1-9][0-9]*))?$'

# The source of truth: [workspace.package] version in the root Cargo.toml.
source_version() {
  awk '/^\[/ { in_pkg = ($0 == "[workspace.package]") } in_pkg && /^version = "/ { gsub(/^version = "|"$/, ""); print; exit }' Cargo.toml
}

core_of() { echo "${1%%-*}"; }

# Checks that $1 is a version a release can take (X.Y.Z, X.Y.Z-alpha.N or X.Y.Z-beta.N).
validate() {
  [[ $1 =~ $SEMVER_RE ]] || die "'$1' is not X.Y.Z, X.Y.Z-alpha.N or X.Y.Z-beta.N (the forms a release can take)"
  return 0
}

# Android's versionCode must only grow. 1_010_000 is above every code ever shipped (0.2.0-beta.3 was
# 1004117; Android refuses a lower code as a downgrade), and the commit count on top keeps it strictly
# increasing. Google Play caps it at 2,100,000,000.
VERSION_CODE_BASE=1010000

# --- the build stamp and the artefact names -------------------------------------------------------

# The commit a build is named after; "dev" outside a git checkout (a packaged tree).
short_sha() {
  git rev-parse --short=7 HEAD 2>/dev/null || printf 'dev'
}

# -dirty when tracked files have changes (scripts/test-version.sh). Untracked and ignored files do not
# count: a scratch folder or a build output must not rename every artefact. A build told its own id
# (DELU_BUILD_ID, from nightly-env or a script) carries that id, not the state of the tree it was
# told from.
dirty_suffix() {
  [ -z "${DELU_BUILD_ID:-}" ] || return 0
  git rev-parse --git-dir >/dev/null 2>&1 || return 0
  if [ -n "$(git status --porcelain --untracked-files=no 2>/dev/null)" ]; then printf -- '-dirty'; fi
}

# The UTC build time in every stamp: YYYYMMDDTHHMMZ, minutes and no colons, so it is SemVer build
# metadata and sorts as text. The ranges are checked so a typo in an override fails instead of naming
# a build 2026-13-40.
BUILD_TIME_RE='^[0-9]{4}(0[1-9]|1[0-2])(0[1-9]|[12][0-9]|3[01])T([01][0-9]|2[0-3])[0-5][0-9]Z$'

# The time a stamp's metadata starts with, when it has one (build_time reads DELU_STAMP back with it).
stamp_time() {
  local meta
  case ${1:-} in *+*) meta=${1#*+} ;; *) return 1 ;; esac
  meta=${meta%%.*}
  [[ $meta =~ $BUILD_TIME_RE ]] || return 1
  printf '%s\n' "$meta"
}

# Unix seconds as a UTC build time, on GNU date (the Linux container) and on BSD/macOS date.
utc_time() {
  local epoch=$1 out
  [[ $epoch =~ ^[0-9]+$ ]] || die "SOURCE_DATE_EPOCH must be whole seconds, got '$epoch'"
  if out=$(date -u -d "@$epoch" +%Y%m%dT%H%MZ 2>/dev/null); then printf '%s\n' "$out"
  else date -u -r "$epoch" +%Y%m%dT%H%MZ; fi
}

# The one UTC build time for this build: the time in DELU_STAMP when a caller names the whole stamp
# (the Linux container gets it from the host), else DELU_BUILD_TIME, else SOURCE_DATE_EPOCH
# (reproducible builds), else this host's clock. Take it once and export DELU_STAMP (or
# DELU_BUILD_TIME), never per artefact: the stamp names the build, so all of its outputs must agree.
build_time() {
  local t
  if [ -n "${DELU_STAMP:-}" ] && t=$(stamp_time "$DELU_STAMP"); then
    :
  elif [ -n "${DELU_BUILD_TIME:-}" ]; then
    t=$DELU_BUILD_TIME
  elif [ -n "${SOURCE_DATE_EPOCH:-}" ]; then
    t=$(utc_time "$SOURCE_DATE_EPOCH")
  else
    t=$(date -u +%Y%m%dT%H%MZ)
  fi
  [[ $t =~ $BUILD_TIME_RE ]] || die "build time '$t' is not YYYYMMDDTHHMMZ (UTC)"
  printf '%s\n' "$t"
}

# Whether this checkout is the release the version names: no pre-release, no tracked change, HEAD at
# v<version>. Untracked files do not stop a release (the same rule as dirty_suffix).
at_release_tag() {
  [ -z "${DELU_PRERELEASE:-}" ] || return 1
  git rev-parse --git-dir >/dev/null 2>&1 || return 1
  [ -z "$(git status --porcelain --untracked-files=no 2>/dev/null)" ] || return 1
  local v tag
  v=$(source_version)
  tag=$(git describe --exact-match --tags --match "v$v" HEAD 2>/dev/null || true)
  [ "$tag" = "v$v" ]
}

# The version this build reports: the source version, with DELU_PRERELEASE on a nightly.
build_version() {
  local v; v=$(source_version)
  if [ -n "${DELU_PRERELEASE:-}" ]; then v="${v%%-*}-$DELU_PRERELEASE"; fi
  printf '%s\n' "$v"
}

# <version>+<YYYYMMDD>T<HHMM>Z[.<sha7>[-dirty]]; DELU_STAMP when a caller names the whole stamp.
build_stamp() {
  if [ -n "${DELU_STAMP:-}" ]; then printf '%s\n' "$DELU_STAMP"; return 0; fi
  local v t sha
  v=$(build_version)
  t=$(build_time)
  if at_release_tag; then printf '%s+%s\n' "$v" "$t"; return 0; fi
  sha=${DELU_BUILD_ID:-$(short_sha)}
  printf '%s+%s.%s%s\n' "$v" "$t" "${sha:0:7}" "$(dirty_suffix)"
}

# The commit of the stamp, with -dirty; empty at a release tag. A caller's DELU_STAMP in the older
# <version>+<sha7> form is read as the commit alone, so a container never loses it.
build_id() {
  local stamp meta
  stamp=$(build_stamp)
  case $stamp in *+*) meta=${stamp#*+} ;; *) printf '\n'; return 0 ;; esac
  case $meta in
    *.*) printf '%s\n' "${meta#*.}" ;;
    *) if stamp_time "$stamp" >/dev/null; then printf '\n'; else printf '%s\n' "$meta"; fi ;;
  esac
}

# The Android versionCode and the macOS CFBundleVersion: strictly increasing with every commit, and
# always above every code the old version-derived scheme shipped.
build_number() {
  local n
  if [ -n "${DELU_BUILD_NUMBER:-}" ]; then
    n=$DELU_BUILD_NUMBER
  else
    n=$(git rev-list --count HEAD 2>/dev/null || true)
    [ -n "$n" ] || die "no git history to count: pass DELU_BUILD_NUMBER (the number must keep growing)"
    n=$(( VERSION_CODE_BASE + n ))
  fi
  # Opt-in floor for local probe builds: the shared Pixel may carry a higher
  # code from a checkout ahead of this one, and `install -r` refuses a
  # downgrade (scripts/pixel-perf.sh sets this from the installed code).
  if [ -n "${DELU_VERSION_CODE_MIN:-}" ] && [ "$DELU_VERSION_CODE_MIN" -gt "$n" ]; then
    n=$DELU_VERSION_CODE_MIN
  fi
  printf '%s\n' "$n"
}

# The file name of a build output, from the stamp (docs/development/versioning.md). No directory.
artifact() {
  local kind=${1:-} abi='' variant='' format='' arch='' profile=dist personal=0 unsigned=0 symbols=0
  [ -n "$kind" ] || die "usage: version.sh artifact KIND [options]"
  shift
  while (( $# )); do
    case $1 in
      --abi) abi=${2:?--abi needs a value}; shift ;;
      --variant) variant=${2:?--variant needs a value}; shift ;;
      --format) format=${2:?--format needs a value}; shift ;;
      --arch) arch=${2:?--arch needs a value}; shift ;;
      --profile) profile=${2:?--profile needs a value}; shift ;;
      --personal) personal=1 ;;
      --unsigned) unsigned=1 ;;
      --symbols) symbols=1 ;;
      *) die "artifact: unknown option $1" ;;
    esac
    shift
  done
  # The APK's ABI is Gradle's (arm64-v8a); file names use the short form.
  case $abi in arm64-v8a) abi=arm64 ;; esac
  local stamp marker='' profile_marker='' dead='' debug=''; stamp=$(build_stamp)
  (( personal )) && marker=personal-
  (( unsigned )) && dead=-unsigned
  # A profiling build keeps the symbol table (scripts/android-build.sh --symbols).
  (( symbols )) && debug=-symbols
  case $kind in
    apk)
      [[ $abi == arm64 || $abi == x86_64 ]] || die "apk: --abi arm64 (or arm64-v8a) or x86_64, got '${abi:-}'"
      [[ $variant == debug || $variant == release ]] || die "apk: --variant debug or release, got '${variant:-}'"
      printf 'delu-pad-%s-%s%s-%s%s%s.apk\n' "$stamp" "$marker" "$abi" "$variant" "$debug" "$dead" ;;
    aab)
      [[ $abi == arm64 || $abi == x86_64 ]] || die "aab: --abi arm64 or x86_64, got '${abi:-}'"
      (( personal || unsigned )) && die "aab: a release bundle is never personal or unsigned"
      printf 'delu-pad-%s-%s-release.aab\n' "$stamp" "$abi" ;;
    linux)
      # The target architecture: x86_64 unless named (scripts/linux-build.sh builds both).
      case $arch in
        '' | x86_64) arch=x86_64 ;;
        arm64 | aarch64) arch=aarch64 ;;
        *) die "linux: --arch arm64 (or aarch64) or x86_64, got '$arch'" ;;
      esac
      # A test build carries its profile in the name; a release has no marker.
      case $profile in
        dist | '') ;;
        test) profile_marker='test-' ;;
        *) die "linux: --profile dist or test, got '$profile'" ;;
      esac
      case $format in
        tar) printf 'delu-pad-%s-%s%s%s.tar.gz\n' "$stamp" "$marker" "$profile_marker" "$arch" ;;
        appimage) printf 'delu-pad-%s-%s%s%s.AppImage\n' "$stamp" "$marker" "$profile_marker" "$arch" ;;
        flatpak) printf 'delu-pad-%s-%s%s%s.flatpak\n' "$stamp" "$marker" "$profile_marker" "$arch" ;;
        *) die "linux: --format tar, appimage or flatpak, got '${format:-}'" ;;
      esac ;;
    macos)
      [[ $arch == arm64 || $arch == x86_64 ]] || die "macos: --arch arm64 or x86_64, got '${arch:-}'"
      case $format in
        zip) printf 'delu-pad-%s-macos-%s%s.zip\n' "$stamp" "$arch" "$dead" ;;
        dmg) printf 'delu-pad-%s-macos-%s%s.dmg\n' "$stamp" "$arch" "$dead" ;;
        dsym) printf 'dSYM-delu-pad-%s-macos-%s.zip\n' "$stamp" "$arch" ;;
        *) die "macos: --format zip, dmg or dsym, got '${format:-}'" ;;
      esac ;;
    alias)
      # The stable name beside the stamped file: scripts and docs never chase a commit id.
      case $format in
        apk)
          if [[ $personal == 1 ]]; then
            [[ $variant == debug ]] || die "alias: a personal build is debug only"
            if [[ $symbols == 1 ]]; then printf 'delu-pad-personal-symbols-latest.apk\n'
            else printf 'delu-pad-personal-latest.apk\n'; fi
          elif [[ $symbols == 1 ]]; then
            [[ $variant == debug ]] || die "alias: a symbolized build is debug only"
            printf 'delu-pad-symbols-latest.apk\n'
          elif [[ $variant == release ]]; then printf 'delu-pad-release%s-latest.apk\n' "$dead"
          else printf 'delu-pad-latest.apk\n'; fi ;;
        aab) printf 'delu-pad-release-latest.aab\n' ;;
        *) die "alias: --format apk or aab, got '${format:-}'" ;;
      esac ;;
    *) die "artifact: unknown kind '$kind' (apk, aab, linux, macos, alias)" ;;
  esac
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
# (A nightly must sort above the last stable and below the coming release.) A pre-release source is used as it is.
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

# --- the next owner release ------------------------------------------------------------------------

# Whether core $1 sorts above core $2 (numeric X.Y.Z comparison; equal or lower returns 1).
core_gt() {
  local a1 a2 a3 b1 b2 b3
  IFS=. read -r a1 a2 a3 <<<"$1"
  IFS=. read -r b1 b2 b3 <<<"$2"
  if (( a1 > b1 )); then return 0; fi
  if (( a1 < b1 )); then return 1; fi
  if (( a2 > b2 )); then return 0; fi
  if (( a2 < b2 )); then return 1; fi
  if (( a3 > b3 )); then return 0; fi
  return 1
}

# The next owner-release version on a channel (docs/development/versioning.md, "Owner releases"):
# every build delivered for the owner or to closed-beta testers is a numbered pre-release of the
# next minor, so the tags alone decide it. Two channels share the minor line with separate
# counters: alpha (the owner's own devices, embedded key; the default) and beta (closed-beta
# testers, no key). SemVer orders them alpha.N < beta.N < the stable core. A pre-release line
# whose core already has a stable tag is finished and never reused; within a live line the
# existing tags win over the source version, except a hand-set source version of the requested
# channel ahead of every tag, which is used as it is. With no live line the base is the higher of
# the latest stable tag and a hand-set untagged stable source, and its minor grows.
owner_next() {
  local channel=alpha src src_core stable='' live_core='' chan_core='' chan_n=0
  local tag ver tcore suffix chan bn n=0 target='' base major minor _
  if (( $# > 1 )); then die "usage: version.sh owner-next [--alpha|--beta]"; fi
  case ${1:-} in
    '' | --alpha) channel=alpha ;;
    --beta) channel=beta ;;
    *) die "owner-next: unknown channel '${1:-}' (want --alpha or --beta)" ;;
  esac
  src=$(source_version)
  validate "$src"
  src_core=$(core_of "$src")
  while IFS= read -r tag; do
    [ -n "$tag" ] || continue
    ver=${tag#v}
    [[ $ver =~ $SEMVER_RE ]] || continue
    tcore=$(core_of "$ver")
    if [ "$ver" = "$tcore" ]; then
      if [ -z "$stable" ] || core_gt "$tcore" "$stable"; then stable=$tcore; fi
    else
      suffix=${ver#"$tcore"-}
      chan=${suffix%%.*}
      bn=${suffix##*.}
      if [ -z "$live_core" ] || core_gt "$tcore" "$live_core"; then live_core=$tcore; fi
      if [ "$chan" = "$channel" ]; then
        if [ -z "$chan_core" ] || core_gt "$tcore" "$chan_core"; then
          chan_core=$tcore; chan_n=$bn
        elif [ "$tcore" = "$chan_core" ] && (( bn > chan_n )); then
          chan_n=$bn
        fi
      fi
    fi
  done <<<"$(git tag -l 'v[0-9]*' 2>/dev/null || true)"
  [ -n "$stable" ] || stable=0.0.0
  if [ -n "$live_core" ] && core_gt "$live_core" "$stable"; then target=$live_core; fi
  if [ "$src" != "$src_core" ] && core_gt "$src_core" "$stable"; then
    if [ -z "$target" ] || core_gt "$src_core" "$target"; then target=$src_core; fi
  fi
  if [ -z "$target" ]; then
    base=$stable
    if [ "$src" = "$src_core" ] && core_gt "$src_core" "$base"; then base=$src_core; fi
    IFS=. read -r major minor _ <<<"$base"
    printf '%s.%s.0-%s.1\n' "$major" "$((minor + 1))" "$channel"
    return 0
  fi
  if [ "$chan_core" = "$target" ]; then n=$chan_n; fi
  if [ "$src_core" = "$target" ] && [[ $src == *-"$channel".* ]]; then
    bn=${src##*.}
    if (( bn > n )); then n=$bn; else n=$((n + 1)); fi
  else
    n=$((n + 1))
  fi
  printf '%s-%s.%s\n' "$target" "$channel" "$n"
}

# --- set and check -------------------------------------------------------------------------------

# Replaces the first version = "..." line of $1.
set_first() {
  local f=$1 v=$2 tmp
  tmp=$(mktemp)
  awk -v v="$v" '!done && /^version = "/ { print "version = \"" v "\""; done = 1; next } { print }' "$f" >"$tmp"
  cat "$tmp" >"$f"; rm -f "$tmp"
}

first_of() { awk '/^version = "/ { gsub(/^version = "|"$/, ""); print; exit }' "$1"; }

# Names of the packages whose version follows ours: the workspace crates (crates/, apps/, xtask) and the web test crate.
ours() {
  local f
  for f in crates/*/Cargo.toml apps/*/Cargo.toml xtask/Cargo.toml crates/delu-llm/web-test/Cargo.toml; do
    awk '/^name = "/ { gsub(/^name = "|"$/, ""); print; exit }' "$f"
  done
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
  for f in "${FIRST_FILES[@]}"; do set_first "$f" "$v"; done # nonempty-array
  for f in "${LOCK_FILES[@]}"; do set_lock "$f" "$v"; done # nonempty-array
  if [[ -f $ISS ]]; then
    tmp=$(mktemp)
    sed -E 's|^([[:space:]]*#define AppVersion ")[^"]*(")|\1'"$v"'\2|' "$ISS" >"$tmp"; cat "$tmp" >"$ISS"; rm -f "$tmp"
  fi
  echo "version set to $v"
  do_check
}

# The drift check is cargo xtask guard version (xtask/src/guard/version.rs).
do_check() {
  cargo run -q -p xtask -- guard version
}

do_show() {
  local v; v=$(source_version)
  validate "$v"
  # One stamp for every row, even if the minute turns while the script runs.
  DELU_STAMP=$(build_stamp); export DELU_STAMP
  printf '%-22s %s\n' "version" "$v"
  printf '%-22s %s\n' "core" "$(core_of "$v")"
  printf '%-22s %s\n' "build time" "$(build_time)"
  printf '%-22s %s\n' "build stamp" "$DELU_STAMP"
  printf '%-22s %s\n' "android versionName" "$DELU_STAMP"
  printf '%-22s %s\n' "android versionCode" "$(build_number)"
  printf '%-22s %s\n' "macOS short version" "$(core_of "$v")"
  printf '%-22s %s\n' "macOS CFBundleVersion" "$(build_number)"
  printf '%-22s %s\n' "APK (debug)" "$(artifact apk --abi arm64 --variant debug)"
  printf '%-22s %s\n' "Linux AppImage" "$(artifact linux --format appimage)"
  printf '%-22s %s\n' "macOS .dmg" "$(artifact macos --arch arm64 --format dmg)"
}

cmd=${1:-show}
shift || true
case $cmd in
  show) do_show ;;
  print) source_version ;;
  core) core_of "$(source_version)" ;;
  stamp) build_stamp ;;
  build-time) build_time ;;
  build-id) build_id ;;
  build-number) build_number ;;
  artifact) artifact "$@" ;;
  validate) [[ $# -eq 1 ]] || die "usage: version.sh validate V"; validate "$1" && echo "$1" ;;
  gradle-args) echo "-PdeluVersionName=$(build_stamp) -PdeluVersionCode=$(build_number)" ;;
  set) [[ $# -eq 1 ]] || die "usage: version.sh set X.Y.Z[-alpha.N|-beta.N]"; do_set "$1" ;;
  owner-next) owner_next "$@" ;;
  check) do_check ;;
  nightly) nightly_args "$@"; echo "$(nightly_base)-nightly.$NIGHTLY_DATE+$(build_time).$NIGHTLY_SHA" ;;
  nightly-env)
    nightly_args "$@"
    t=$(build_time)
    stamp="$(nightly_base)-nightly.$NIGHTLY_DATE+$t.$NIGHTLY_SHA"
    echo "DELU_PRERELEASE=nightly.$NIGHTLY_DATE"
    echo "DELU_BUILD_ID=$NIGHTLY_SHA"
    echo "DELU_BUILD_TIME=$t"
    echo "DELU_BUILD_NUMBER=$(nightly_code)"
    echo "DELU_STAMP=$stamp"
    echo "DELU_NIGHTLY_VERSION=$stamp"
    ;;
  -h|--help|help) sed -n '2,/^set -euo pipefail$/p' "${BASH_SOURCE[0]}" | sed '$d' | sed 's/^# \{0,1\}//' ;;
  *) die "unknown command '$cmd' (try: scripts/version.sh help)" ;;
esac
