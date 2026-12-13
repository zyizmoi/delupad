#!/usr/bin/env bash
# Closed-beta macOS package: the dist build with the `beta` Cargo feature (sync greyed out,
# "Coming soon"; no sync round can start), packed by scripts/release.sh as an ad-hoc signed,
# unnotarized .dmg (and the updater .zip from the same bundle) for the tester guide in
# docs/beta/. One run is one build; the artefacts land in a dist-release.* folder in the repo
# root (git-ignored), named by scripts/version.sh with the -unsigned marker.
#
#   scripts/beta-mac.sh        arm64 (or the host arch) .dmg; MACOS_TARGET=x86_64-apple-darwin for Intel
#
# SIGNING_IDENTITY must stay unset or "-": a real identity would notarize and publish-track a
# package that is meant to stay an unsigned tester build.
set -euo pipefail
# DELU_PRERELEASE=beta (unless the caller set it) puts the beta marker in the stamp, so the
# artefacts (delu-pad-0.1.0-beta+<stamp>-macos-<arch>-unsigned.dmg) and the About stamp can
# never be mistaken for a plain ad-hoc CI package built from the same commit.
cd "$(dirname "${BASH_SOURCE[0]}")/.."
if [ -n "${SIGNING_IDENTITY:-}" ] && [ "$SIGNING_IDENTITY" != - ]; then
  echo "beta-mac.sh: SIGNING_IDENTITY is set to a real identity; the beta package is ad-hoc signed only (unset it, or set it to -)" >&2
  exit 1
fi
export SIGNING_IDENTITY=-
export DELU_APP_FEATURES=beta
export DELU_PRERELEASE="${DELU_PRERELEASE:-beta}"
exec scripts/release.sh
