#!/usr/bin/env bash
# The build stamp's rules that are easy to break (scripts/version.sh, docs/development/versioning.md):
# every build carries the UTC build time, SOURCE_DATE_EPOCH and DELU_BUILD_TIME name it, untracked
# files do not mark a build -dirty, a tracked change does, a release tag keeps the time but drops the
# commit, the Linux container's DELU_STAMP is read back, and the Android/macOS versionCode only grows
# and stays above the retired scheme's floor, one higher with every commit. A second throwaway
# repository then proves the owner release flow (scripts/release-internal.sh): next-N from the tags
# on both channels (alpha by default, beta), the dirty-tree and non-main refusals, the dry run, an
# alpha tag's clean stamp, and both changelog generators. Runs in throwaway git repositories: no
# cargo, no network, no build.
set -euo pipefail
# Throwaway repos must not inherit signing keys or an editor from the developer's git config.
export GIT_EDITOR=true GIT_TERMINAL_PROMPT=0
here=$(cd "$(dirname "$0")" && pwd)
repo=$(mktemp -d "${TMPDIR:-/tmp}/delu-version-test.XXXXXX")
trap 'rm -rf "$repo" "${repo2:-}"' EXIT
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
# --- owner releases: scripts/release-internal.sh in a second throwaway repository -------------------
# Shaped like the real tree where it matters: every file version.sh set rewrites, a stub cargo for
# the drift check (xtask's guard is proved in the real tree), and git-cliff's owner config.
repo2=$(mktemp -d "${TMPDIR:-/tmp}/delu-owner-test.XXXXXX")
mkdir -p "$repo2/scripts" "$repo2/cicd" "$repo2/stubbin" "$repo2/crates/delu-ai" \
  "$repo2/crates/delu-llm/web-test" "$repo2/apps/delu-pad" "$repo2/xtask" "$repo2/platforms/windows"
cp "$here/version.sh" "$here/release-internal.sh" "$repo2/scripts/"
cp "$here/../cicd/cliff-owner.toml" "$repo2/cicd/cliff-owner.toml"
printf '[workspace.package]\nversion = "0.1.0"\n' > "$repo2/Cargo.toml"
printf '[package]\nname = "delu-ai"\nversion.workspace = true\n' > "$repo2/crates/delu-ai/Cargo.toml"
printf '[package]\nname = "delu-llm-web-test"\nversion = "0.1.0"\n' > "$repo2/crates/delu-llm/web-test/Cargo.toml"
printf '[package]\nname = "delu-pad"\nversion.workspace = true\n' > "$repo2/apps/delu-pad/Cargo.toml"
printf '[package]\nname = "xtask"\nversion.workspace = true\n' > "$repo2/xtask/Cargo.toml"
: > "$repo2/Cargo.lock"
: > "$repo2/crates/delu-llm/web-test/Cargo.lock"
printf '#define AppVersion "0.1.0"\n' > "$repo2/platforms/windows/delu-pad.iss"
printf '# Changelog\n\n## [0.1.0] - 2026-12-04\n\n### Added\n\n- Foundation build.\n' > "$repo2/CHANGELOG.md"
printf 'stubbin/\n' > "$repo2/.gitignore"
printf '#!/bin/sh\nexit 0\n' > "$repo2/stubbin/cargo"
chmod +x "$repo2/stubbin/cargo"
cd "$repo2"
git init -q -b main
git config user.email test@delu.invalid
git config user.name test
git config --local tag.gpgsign false
git config --local commit.gpgsign false
export PATH="$repo2/stubbin:$PATH"
git add -A
git commit -qm "feat: foundation build"
git tag -a v0.1.0 -m "Delupad 0.1.0"
git commit -q --allow-empty -m "feat(reader): margin notes fade in

Release-Note: Margin notes now fade in softly instead of appearing at once."
git commit -q --allow-empty -m "fix(sync): keep unknown events on merge"
git commit -q --allow-empty -m "docs: tidy the readme"
# release-internal.sh puts $HOME/.cargo/bin first, so HOME moves too or the real cargo wins over the stub.
owner() { HOME="$repo2/stubbin/home" bash scripts/release-internal.sh "$@"; }

# Next-N comes from the tags, per channel: after the stable 0.1.0 the first alpha is
# 0.2.0-alpha.1 and the first beta (same minor line, separate counter) is 0.2.0-beta.1.
[ "$(bash scripts/version.sh owner-next)" = "0.2.0-alpha.1" ] \
  || fail "owner-next after v0.1.0: $(bash scripts/version.sh owner-next)"
[ "$(bash scripts/version.sh owner-next --beta)" = "0.2.0-beta.1" ] \
  || fail "owner-next --beta after v0.1.0: $(bash scripts/version.sh owner-next --beta)"

# A dry run prints the plan (alpha by default) and changes nothing: no version, no tag, no tree change.
if ! dry=$(owner --dry-run); then fail "a clean dry run failed"; fi
grep -q '0.2.0-alpha.1' <<<"$dry" || fail "the dry run did not name the next version: $dry"
grep -q 'channel: alpha' <<<"$dry" || fail "the dry run did not name the alpha channel: $dry"
[ "$(bash scripts/version.sh print)" = "0.1.0" ] || fail "the dry run changed the version"
if git rev-parse -q --verify refs/tags/v0.2.0-alpha.1 >/dev/null 2>&1; then fail "the dry run made the tag"; fi
[ -z "$(git status --porcelain --untracked-files=no)" ] || fail "the dry run dirtied the tree"

# Not on main: refused. A tracked change: refused, dry run or not. Both are restored after.
git checkout -qb feature-test
if owner --dry-run >/dev/null 2>&1; then fail "a non-main checkout passed the dry run"; fi
git checkout -q main
git branch -qD feature-test
printf '\n# changed\n' >> Cargo.toml
if owner >/dev/null 2>&1; then fail "a dirty tree was released"; fi
if owner --dry-run >/dev/null 2>&1; then fail "a dirty tree passed the dry run"; fi
git checkout -q -- Cargo.toml

# The real run (alpha, the default): version set everywhere, one release commit with the trailer,
# an annotated tag, and a changelog section (whichever generator the host has) above the 0.1.0 one.
owner >/dev/null || fail "the owner release run failed"
[ "$(bash scripts/version.sh print)" = "0.2.0-alpha.1" ] \
  || fail "version after the release: $(bash scripts/version.sh print)"
[ "$(git tag -l --format='%(objecttype)' v0.2.0-alpha.1)" = "tag" ] \
  || fail "v0.2.0-alpha.1 is not an annotated tag"
[ "$(git log -1 --format=%s)" = "chore(release): 0.2.0-alpha.1" ] \
  || fail "release commit subject: $(git log -1 --format=%s)"
[ "$(git log -1 --format=%b | grep -v '^$' | tail -n 1)" = "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>" ] \
  || fail "release commit trailer: $(git log -1 --format=%b)"
[ "$(bash scripts/version.sh owner-next)" = "0.2.0-alpha.2" ] \
  || fail "owner-next after alpha.1: $(bash scripts/version.sh owner-next)"
[ "$(bash scripts/version.sh owner-next --beta)" = "0.2.0-beta.1" ] \
  || fail "owner-next --beta after alpha.1: $(bash scripts/version.sh owner-next --beta)"
grep -q '^## \[0.2.0-alpha.1\] - ' CHANGELOG.md || fail "the changelog has no alpha.1 section"
grep -Eq 'Margin notes now fade|Margin notes fade' CHANGELOG.md \
  || fail "the changelog lost the reader entry"
grep -q 'Keep unknown events on merge' CHANGELOG.md || fail "the changelog lost the fix entry"
if grep -qi 'tidy the readme' CHANGELOG.md; then fail "the changelog lists a docs commit"; fi
alpha_line=$(grep -n '^## \[0.2.0-alpha.1\]' CHANGELOG.md | cut -d: -f1)
stable_line=$(grep -n '^## \[0.1.0\]' CHANGELOG.md | cut -d: -f1)
[ "$alpha_line" -lt "$stable_line" ] || fail "the changelog sections are not newest first"

# Builds from the alpha tag carry the clean version: the stamp drops the commit, the core is the
# numeric minor, and artefact names carry the whole alpha version.
[ "$(at stamp)" = "0.2.0-alpha.1+$time" ] || fail "the alpha tag stamp: $(at stamp)"
[ -z "$(at build-id)" ] || fail "the alpha tag kept a commit"
[ "$(at core)" = "0.2.0" ] || fail "the alpha core: $(at core)"
[ "$(at artifact macos --arch arm64 --format dmg)" = "delu-pad-0.2.0-alpha.1+$time-macos-arm64.dmg" ] \
  || fail "the alpha dmg name: $(at artifact macos --arch arm64 --format dmg)"

# No commits since the tag: refused. One perf commit through the forced fallback parser on the
# beta channel: 0.2.0-beta.1, its own counter, on the same minor line.
if owner --dry-run >/dev/null 2>&1; then fail "a release with no new commits passed"; fi
git commit -q --allow-empty -m "perf: a calmer folder scan"
GIT_CLIFF=/nonexistent-delupad-cliff owner --beta >/dev/null || fail "the fallback beta release failed"
[ "$(bash scripts/version.sh print)" = "0.2.0-beta.1" ] \
  || fail "the fallback release version: $(bash scripts/version.sh print)"
grep -q '^## \[0.2.0-beta.1\] - ' CHANGELOG.md || fail "the fallback changelog section is missing"
grep -q 'A calmer folder scan' CHANGELOG.md || fail "the fallback changelog lost the perf entry"
[ "$(bash scripts/version.sh owner-next --beta)" = "0.2.0-beta.2" ] \
  || fail "owner-next --beta after beta.1: $(bash scripts/version.sh owner-next --beta)"
[ "$(bash scripts/version.sh owner-next)" = "0.2.0-alpha.2" ] \
  || fail "owner-next after the beta interleave: $(bash scripts/version.sh owner-next)"

# The alpha counter continues where it left off, unaffected by the beta in between.
git commit -q --allow-empty -m "fix(sync): a calmer conflict note"
owner >/dev/null || fail "the second alpha release failed"
[ "$(bash scripts/version.sh print)" = "0.2.0-alpha.2" ] \
  || fail "the second alpha version: $(bash scripts/version.sh print)"
[ "$(git log -1 --format=%s)" = "chore(release): 0.2.0-alpha.2" ] \
  || fail "second alpha commit subject: $(git log -1 --format=%s)"
grep -q '^## \[0.2.0-alpha.2\] - ' CHANGELOG.md || fail "the alpha.2 changelog section is missing"
[ "$(bash scripts/version.sh owner-next)" = "0.2.0-alpha.3" ] \
  || fail "owner-next after alpha.2: $(bash scripts/version.sh owner-next)"
[ "$(bash scripts/version.sh owner-next --beta)" = "0.2.0-beta.2" ] \
  || fail "owner-next --beta after alpha.2: $(bash scripts/version.sh owner-next --beta)"
# A section written by hand before the release stays the only one for that version.
printf '# Changelog\n\n## [0.2.0-alpha.3] - 2026-12-05\n\n- Written by hand.\n\n' >"$repo2/section"
tail -n +3 CHANGELOG.md >>"$repo2/section"
mv "$repo2/section" CHANGELOG.md
git commit -qam "docs: notes for alpha.3"
git commit -q --allow-empty -m "fix(sync): keep the order of two edits"
dry=$(owner --dry-run) || fail "a dry run with a hand-written section failed"
grep -q 'already has its section' <<<"$dry" || fail "the dry run did not say the section is kept: $dry"
cp CHANGELOG.md "$repo2/.git/notes-before"
owner >/dev/null || fail "the release with a hand-written section failed"
[ "$(bash scripts/version.sh print)" = "0.2.0-alpha.3" ] \
  || fail "the version with a hand-written section: $(bash scripts/version.sh print)"
[ "$(grep -c '^## \[0.2.0-alpha.3\]' CHANGELOG.md)" = 1 ] \
  || fail "a second alpha.3 section was added"
cmp -s CHANGELOG.md "$repo2/.git/notes-before" || fail "the hand-written changelog was changed"
[ "$(git tag -l --format='%(objecttype)' v0.2.0-alpha.3)" = "tag" ] || fail "no alpha.3 tag"
echo "test-version.sh: ok (stamp $now, release stamp 1.2.3+$time, versionCode $before -> $after, owner releases 0.2.0-alpha.1 -> 0.2.0-beta.1 -> 0.2.0-alpha.2)"
