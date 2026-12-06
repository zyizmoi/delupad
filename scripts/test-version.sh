#!/usr/bin/env bash
# The build stamp's rules that are easy to break (scripts/version.sh, docs/development/versioning.md):
# untracked files do not mark a build -dirty (the release checkout gets a coordinator's scratch
# folder), and the Android/macOS versionCode only grows and stays above the retired scheme's floor.
# Runs in a throwaway git repository: no cargo, no network, no build.
set -euo pipefail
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
git add -A
git commit -qm init

fail() { echo "test-version.sh: $*" >&2; exit 1; }
stamp() { bash scripts/version.sh stamp; }
sha=$(git rev-parse --short=7 HEAD)

# An untracked file does not dirty the build: a scratch folder beside the checkout is not a change.
printf 'scratch\n' > scratch.txt
[ "$(stamp)" = "1.2.3+$sha" ] || fail "an untracked file marked the build dirty: $(stamp)"
[ "$(bash scripts/version.sh build-id)" = "$sha" ] || fail "build-id counted an untracked file"

# A clean tagged tree with an untracked file is still the release: the stamp is the bare version.
git tag v1.2.3
[ "$(stamp)" = "1.2.3" ] || fail "an untracked file stopped the release tag: $(stamp)"
git tag -d v1.2.3 >/dev/null

# A change to a tracked file is dirty.
printf '\n# changed\n' >> Cargo.toml
dirty=$(stamp)
[ "$dirty" = "1.2.3+$sha-dirty" ] || fail "a tracked change did not mark the build dirty: $dirty"
git checkout -q -- Cargo.toml

# The Linux artefact names carry the architecture: x86_64 when unnamed (every existing caller), and
# aarch64 when asked (scripts/linux-build.sh --arch aarch64).
art() { bash scripts/version.sh artifact linux "$@"; }
[ "$(art --format tar)" = "delu-pad-1.2.3+$sha-x86_64.tar.gz" ] || fail "linux tar name: $(art --format tar)"
[ "$(art --arch aarch64 --format appimage)" = "delu-pad-1.2.3+$sha-aarch64.AppImage" ] \
  || fail "linux aarch64 name: $(art --arch aarch64 --format appimage)"
[ "$(art --arch arm64 --format tar --personal)" = "delu-pad-1.2.3+$sha-personal-aarch64.tar.gz" ] \
  || fail "linux arm64 personal name: $(art --arch arm64 --format tar --personal)"

# The versionCode is the base plus the commit count: above every code the retired scheme shipped
# (0.1.0 was 100099 on the owner's phone; a lower one is refused as a downgrade), and one higher
# with every commit.
code() { bash scripts/version.sh build-number; }
before=$(code)
[ "$before" -gt 100099 ] || fail "versionCode $before is not above the retired scheme's 100099"
git commit -q --allow-empty -m next
after=$(code)
[ "$after" -eq $(( before + 1 )) ] || fail "a commit changed the versionCode by $(( after - before )), not 1"
echo "test-version.sh: ok (dirty stamp $dirty, versionCode $before -> $after)"
