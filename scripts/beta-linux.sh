#!/usr/bin/env bash
# Closed-beta Linux package: the dist build with the `beta` Cargo feature (sync greyed out,
# "Coming soon"; no sync round can start), packed by scripts/linux-build.sh as a tarball and
# an AppImage for the tester guide in docs/beta/. Arguments pass through (--arch aarch64,
# --profile test, --smoke, --preflight); one run is one container build and the whole run
# queues itself like every linux-build.sh run, labelled `beta-linux <version>` here.
#
#   scripts/beta-linux.sh                     x86_64 tarball and AppImage
#   scripts/beta-linux.sh --arch aarch64      the same for arm64 Linux
# DELU_PRERELEASE=beta (unless the caller set it) puts the beta marker in the stamp, so the
# artefacts (delu-pad-0.1.0-beta+<stamp>-<arch>.AppImage) can never be mistaken for a plain
# release build from the same commit.
#
# DELU_APP_FEATURES=beta is the one feature variant linux-build.sh scans: the packaged
# binaries run through cargo xtask guard no-dev-keys --no-build exactly like the plain
# release build, and a scan failure stops the run (no tester artefact ships unscanned).
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
# linux-build.sh queues the whole run as one heavy task; the label names the beta cut. Priority
# is not set here: scripts/queue.sh takes DELU_QUEUE_PRIORITY, then the per-worktree file.
label_version=$(scripts/version.sh print)
case $label_version in
  *-*) ;;
  *) label_version="$label_version-${DELU_PRERELEASE:-beta}" ;;
esac
exec env DELU_APP_FEATURES=beta "DELU_PRERELEASE=${DELU_PRERELEASE:-beta}" "DELU_QUEUE_LABEL=${DELU_QUEUE_LABEL:-beta-linux $label_version}" scripts/linux-build.sh "$@"
