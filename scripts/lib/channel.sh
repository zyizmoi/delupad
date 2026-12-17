# shellcheck shell=bash
# The beta channel, decided in one place for the packaging scripts. Sourced by bash and zsh.

# numbered_beta ROOT: the checkout at ROOT is at a numbered beta (X.Y.Z-beta.N), and no caller
# renamed the pre-release (a nightly does). Such a build carries the app's `beta` feature.
numbered_beta() {
  [ -z "${DELU_PRERELEASE:-}" ] || return 1
  case $("$1/scripts/version.sh" print) in
    *-beta.[1-9]*) return 0 ;;
    *) return 1 ;;
  esac
}

# mark_beta ROOT: what beta-mac.sh and beta-linux.sh do before building. A plain version is stamped
# X.Y.Z-beta, so a beta package is never taken for a release build of the same commit. A version
# with a numbered pre-release keeps its number: version.sh would replace all of it with
# DELU_PRERELEASE. Sets BETA_VERSION, the version for the queue label.
mark_beta() {
  BETA_VERSION=$("$1/scripts/version.sh" print)
  case $BETA_VERSION in
    *-beta.[0-9]* | *-alpha.[0-9]* | *-nightly.[0-9]*) ;;
    *) export DELU_PRERELEASE="${DELU_PRERELEASE:-beta}" ;;
  esac
  case $BETA_VERSION in
    *-*) ;;
    *) BETA_VERSION="$BETA_VERSION-${DELU_PRERELEASE:-beta}" ;;
  esac
}
