#!/usr/bin/env bash
# Closed-beta Linux package: the dist build with the `beta` Cargo feature (sync greyed out,
# "Coming soon"; no sync round can start), packed by scripts/linux-build.sh as a tarball and
# an AppImage for the tester guide in docs/beta/. Arguments pass through (--arch aarch64,
# --profile test, --smoke, --preflight); one run is one container build and the whole run
# queues itself like every linux-build.sh run.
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
exec env DELU_APP_FEATURES=beta "DELU_PRERELEASE=${DELU_PRERELEASE:-beta}" scripts/linux-build.sh "$@"
