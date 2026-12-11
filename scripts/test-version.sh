#!/usr/bin/env bash
# The build stamp's rules that are easy to break (scripts/version.sh, docs/development/versioning.md):
# every build carries the UTC build time, SOURCE_DATE_EPOCH and DELU_BUILD_TIME name it, untracked
# files do not mark a build -dirty, a tracked change does, a release tag keeps the time but drops the
# commit, the Linux container's DELU_STAMP is read back, and the Android/macOS versionCode only grows
# and stays above the retired scheme's floor. Runs in a throwaway git repository: no cargo, no
# network, no build.
set -euo pipefail
# Throwaway repos must not inherit signing keys or an editor from the developer's git config.
export GIT_EDITOR=true GIT_TERMINAL_PROMPT=0
here=$(cd "$(dirname "$0")" && pwd)
repo=$(mktemp -d "${TMPDIR:-/tmp}/delu-version-test.XXXXXX")
trap 'rm -rf "$repo"' EXIT
mkdir -p "$repo/scripts"
cp "$here/version.sh" "$repo/scripts/version.sh"
printf '[workspace.package]\nversion = "1.2.3"\n' > "$repo/Cargo.toml"
cd "$repo"
git init -q
git config user.email test@delu.invalid
git config user.name test
git config --local tag.gpgsign false
git config --local commit.gpgsign false
git add -A
git commit -qm init

fail() { echo "test-version.sh: $*" >&2; exit 1; }
# A fixed build time keeps every expected name stable; the clock is tested on its own below.
at() { DELU_BUILD_TIME=20260102T0304Z bash scripts/version.sh "$@"; }
sha=$(git rev-parse --short=7 HEAD)
time=20260102T0304Z

# The default takes this host's UTC clock, once, as YYYYMMDDTHHMMZ (minutes, no colons).
before=$(date -u +%Y%m%dT%H%MZ)
now=$(bash scripts/version.sh stamp)
after=$(date -u +%Y%m%dT%H%MZ)
case $now in
  "1.2.3+$before.$sha" | "1.2.3+$after.$sha") ;;
  *) fail "the clock stamp is $now, not 1.2.3+<$before..$after>.$sha" ;;
esac

# DELU_BUILD_TIME names the time, and the three commands agree on it.
[ "$(at stamp)" = "1.2.3+$time.$sha" ] || fail "the named build time is not in the stamp: $(at stamp)"
[ "$(at build-time)" = "$time" ] || fail "build-time: $(at build-time)"
[ "$(at build-id)" = "$sha" ] || fail "build-id: $(at build-id)"

# SOURCE_DATE_EPOCH gives the same time on GNU and BSD date: 1700000000 is 2023-11-14 22:13:20 UTC.
sde=$(SOURCE_DATE_EPOCH=1700000000 bash scripts/version.sh stamp)
[ "$sde" = "1.2.3+20231114T2213Z.$sha" ] || fail "SOURCE_DATE_EPOCH gave $sde"
# An explicit DELU_BUILD_TIME is the sharper override.
both=$(DELU_BUILD_TIME=$time SOURCE_DATE_EPOCH=1700000000 bash scripts/version.sh stamp)
[ "$both" = "1.2.3+$time.$sha" ] || fail "DELU_BUILD_TIME lost to SOURCE_DATE_EPOCH: $both"
if DELU_BUILD_TIME=yesterday bash scripts/version.sh stamp >/dev/null 2>&1; then
  fail "a malformed DELU_BUILD_TIME was accepted"
fi
if DELU_BUILD_TIME=20261340T0412Z bash scripts/version.sh stamp >/dev/null 2>&1; then
  fail "an impossible DELU_BUILD_TIME (month 13, day 40) was accepted"
fi

# An untracked file does not dirty the build: a scratch folder beside the checkout is not a change.
printf 'scratch\n' > scratch.txt
[ "$(at stamp)" = "1.2.3+$time.$sha" ] || fail "an untracked file marked the build dirty: $(at stamp)"
[ "$(at build-id)" = "$sha" ] || fail "build-id counted an untracked file"

# A change to a tracked file is dirty, in both the stamp and its commit.
printf '\n# changed\n' >> Cargo.toml
[ "$(at stamp)" = "1.2.3+$time.$sha-dirty" ] || fail "a tracked change did not mark the build dirty: $(at stamp)"
[ "$(at build-id)" = "$sha-dirty" ] || fail "build-id lost -dirty: $(at build-id)"
# A build told its own id carries that id, not the state of the tree it was told from.
[ "$(DELU_BUILD_ID=abcdef0 DELU_BUILD_TIME=$time bash scripts/version.sh stamp)" = "1.2.3+$time.abcdef0" ] \
  || fail "DELU_BUILD_ID did not name the build: $(DELU_BUILD_ID=abcdef0 DELU_BUILD_TIME=$time bash scripts/version.sh stamp)"
git checkout -q -- Cargo.toml

# A nightly: the date in the pre-release, the time and the commit in the metadata, and the DAG's
# environment carries the whole stamp so every artefact of one run agrees.
nightly=$(at nightly --date 20261204 --sha abcdef0)
[ "$nightly" = "1.2.3-nightly.20261204+$time.abcdef0" ] || fail "the nightly version: $nightly"
env_out=$(at nightly-env --date 20261204 --sha abcdef0 --run 7)
grep -qx "DELU_PRERELEASE=nightly.20261204" <<<"$env_out" || fail "nightly-env: no DELU_PRERELEASE"
grep -qx "DELU_BUILD_ID=abcdef0" <<<"$env_out" || fail "nightly-env: no DELU_BUILD_ID"
grep -qx "DELU_BUILD_TIME=$time" <<<"$env_out" || fail "nightly-env: no DELU_BUILD_TIME"
grep -qx "DELU_BUILD_NUMBER=26120407" <<<"$env_out" || fail "nightly-env: no nightly versionCode"
grep -qx "DELU_STAMP=$nightly" <<<"$env_out" || fail "nightly-env: DELU_STAMP is not the nightly version"
grep -qx "DELU_NIGHTLY_VERSION=$nightly" <<<"$env_out" || fail "nightly-env: version and stamp differ"

# The Linux container reads the host's stamp back: the whole stamp, its time and its commit.
[ "$(DELU_STAMP="1.2.3+$time.$sha" bash scripts/version.sh stamp)" = "1.2.3+$time.$sha" ] \
  || fail "DELU_STAMP was not used as the stamp"
[ "$(DELU_STAMP="1.2.3+$time.$sha" bash scripts/version.sh build-id)" = "$sha" ] \
  || fail "DELU_STAMP's commit was not read back"
[ "$(DELU_STAMP="1.2.3+$time.$sha" bash scripts/version.sh build-time)" = "$time" ] \
  || fail "DELU_STAMP's time was not read back"
[ -z "$(DELU_STAMP="1.2.3+$time" bash scripts/version.sh build-id)" ] \
  || fail "a release stamp in the container still named a commit"
[ "$(DELU_STAMP="1.2.3+$time.abcdef0" bash scripts/version.sh artifact macos --arch arm64 --format dmg)" \
  = "delu-pad-1.2.3+$time.abcdef0-macos-arm64.dmg" ] \
  || fail "the container's artefact name does not carry DELU_STAMP"

# A clean tagged tree with an untracked file is still the release: the time stays, the commit goes.
git tag v1.2.3
[ "$(at stamp)" = "1.2.3+$time" ] || fail "an untracked file stopped the release tag: $(at stamp)"
[ -z "$(at build-id)" ] || fail "the release tag kept a commit: $(at build-id)"
[ "$(DELU_BUILD_TIME=20260102T0305Z bash scripts/version.sh stamp)" = "1.2.3+20260102T0305Z" ] \
  || fail "two release builds cannot be told apart by their time"
[ "$(SOURCE_DATE_EPOCH=1700000000 bash scripts/version.sh stamp)" = "1.2.3+20231114T2213Z" ] \
  || fail "a release build ignored SOURCE_DATE_EPOCH"
git tag -d v1.2.3 >/dev/null

# The Linux artefact names carry the architecture: x86_64 when unnamed (every existing caller), and
# aarch64 when asked (scripts/linux-build.sh --arch aarch64).
art() { at artifact linux "$@"; }
[ "$(art --format tar)" = "delu-pad-1.2.3+$time.$sha-x86_64.tar.gz" ] || fail "linux tar name: $(art --format tar)"
[ "$(art --arch aarch64 --format appimage)" = "delu-pad-1.2.3+$time.$sha-aarch64.AppImage" ] \
  || fail "linux aarch64 name: $(art --arch aarch64 --format appimage)"
[ "$(art --arch arm64 --format tar --personal)" = "delu-pad-1.2.3+$time.$sha-personal-aarch64.tar.gz" ] \
  || fail "linux arm64 personal name: $(art --arch arm64 --format tar --personal)"
[ "$(art --format tar --profile test)" = "delu-pad-1.2.3+$time.$sha-test-x86_64.tar.gz" ] \
  || fail "linux test tar name: $(art --format tar --profile test)"
[ "$(art --arch aarch64 --format appimage --profile test)" = "delu-pad-1.2.3+$time.$sha-test-aarch64.AppImage" ] \
  || fail "linux test aarch64 name: $(art --arch aarch64 --format appimage --profile test)"
[ "$(art --format flatpak --personal)" = "delu-pad-1.2.3+$time.$sha-personal-x86_64.flatpak" ] \
  || fail "linux personal flatpak name: $(art --format flatpak --personal)"
[ "$(art --arch aarch64 --format flatpak --profile test)" = "delu-pad-1.2.3+$time.$sha-test-aarch64.flatpak" ] \
  || fail "linux test flatpak name: $(art --arch aarch64 --format flatpak --profile test)"

# The versionCode is the base plus the commit count: above every code the retired scheme shipped
# (0.1.0 was 100099 on the owner's phone; a lower one is refused as a downgrade), and one higher
# with every commit. The stamp's time must not enter it.
code() { bash scripts/version.sh build-number; }
before=$(code)
[ "$before" -gt 100099 ] || fail "versionCode $before is not above the retired scheme's 100099"
git commit -q --allow-empty -m next
after=$(code)
[ "$after" -eq $(( before + 1 )) ] || fail "a commit changed the versionCode by $(( after - before )), not 1"
echo "test-version.sh: ok (stamp $now, release stamp 1.2.3+$time, versionCode $before -> $after)"
