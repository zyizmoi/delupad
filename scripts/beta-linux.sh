#!/usr/bin/env bash
# Beta Linux package: the dist build with the `beta` Cargo feature (git sync locked,
# "Coming soon"; Delu Sync on, marked Beta), packed by scripts/linux-build.sh as a tarball and
# an AppImage for the tester guide in docs/beta/. Arguments pass through (--arch aarch64,
# --profile test, --smoke, --preflight); one run is one container build.
#
#   scripts/beta-linux.sh                     x86_64 tarball and AppImage
#   scripts/beta-linux.sh --arch aarch64      the same for arm64 Linux
# A plain version is stamped X.Y.Z-beta, so the artefacts (delu-pad-0.1.0-beta+<stamp>-<arch>.AppImage)
# can never be mistaken for a plain release build from the same commit; a numbered beta keeps its
# number (delu-pad-0.2.0-beta.3+<stamp>-<arch>.AppImage). Same rule as beta-mac.sh (lib/channel.sh).
#
# DELU_APP_FEATURES=beta is the one feature variant linux-build.sh scans: the packaged
# binaries run through cargo xtask guard no-dev-keys --no-build exactly like the plain
# release build, and a scan failure stops the run (no tester artefact ships unscanned).
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
# shellcheck source=lib/channel.sh
. scripts/lib/channel.sh
mark_beta .
exec env DELU_APP_FEATURES=beta scripts/linux-build.sh "$@"
