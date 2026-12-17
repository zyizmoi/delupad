#!/usr/bin/env bash
# Closed-beta macOS package: the dist build with the `beta` Cargo feature (sync greyed out,
# "Coming soon"; no sync round can start), packed by scripts/release.sh as an ad-hoc signed,
# unnotarized .dmg (and the updater .zip from the same bundle) for the tester guide in
# docs/beta/. One run is one build, queued as one heavy task by scripts/release.sh and labelled
# `beta-mac <version>` (docs/development/build-queue.md); the artefacts land in a dist-release.*
# folder in the repo root (git-ignored), named by scripts/version.sh with the -unsigned marker.
#
#   scripts/beta-mac.sh        arm64 (or the host arch) .dmg; MACOS_TARGET=x86_64-apple-darwin for Intel
#
# SIGNING_IDENTITY must stay unset or "-": a real identity would notarize and publish-track a
# package that is meant to stay an unsigned tester build.
set -euo pipefail
# A plain version is stamped X.Y.Z-beta, so the artefacts
# (delu-pad-0.1.0-beta+<stamp>-macos-<arch>-unsigned.dmg) and the About stamp can never be
# mistaken for a plain ad-hoc CI package built from the same commit; a numbered beta keeps its
# number. Same rule as beta-linux.sh (lib/channel.sh).
cd "$(dirname "${BASH_SOURCE[0]}")/.."
if [ -n "${SIGNING_IDENTITY:-}" ] && [ "$SIGNING_IDENTITY" != - ]; then
  echo "beta-mac.sh: SIGNING_IDENTITY is set to a real identity; the beta package is ad-hoc signed only (unset it, or set it to -)" >&2
  exit 1
fi
export SIGNING_IDENTITY=-
# Shipped beta builds never carry the updater (owner decision, 14 Dec 2026): even a caller
# who exported WITH_UPDATER=1 gets the manual-install beta, and is told why.
if [ "${WITH_UPDATER:-0}" = 1 ]; then
  echo "beta-mac.sh: WITH_UPDATER=1 would put the updater in a shipped beta; it stays off until Developer ID signing (tests and dev builds may turn it on)" >&2
  exit 1
fi
export WITH_UPDATER=0
export DELU_APP_FEATURES=beta
# shellcheck source=lib/channel.sh
. scripts/lib/channel.sh
mark_beta .
# The label names the cut on the one queued task release.sh creates (`beta-mac 0.2.0-beta.1`,
# or `beta-mac 0.1.0-beta` for a plain version). A caller's DELU_QUEUE_LABEL wins. Priority is not
# set here: scripts/queue.sh takes DELU_QUEUE_PRIORITY, then the per-worktree priority file, so the
# beta cut keeps its place.
exec env "DELU_QUEUE_LABEL=${DELU_QUEUE_LABEL:-beta-mac $BETA_VERSION}" scripts/release.sh
