# shellcheck shell=bash
# The beta channel, decided in one place for the packaging scripts. Sourced by bash and zsh.

# is_beta ROOT: the checkout at ROOT is at a version testers get. Every 0.x version is a beta; 1.0.0 is
# the first that is not (docs/development/versioning.md). An alpha is the maintainer's own, and a caller
# who renamed the pre-release (a nightly does) decides alone. A beta carries the app's `beta` feature.
is_beta() {
  [ -z "${DELU_PRERELEASE:-}" ] || return 1
  case $("$1/scripts/version.sh" print) in
    *-alpha.*) return 1 ;;
    0.*) return 0 ;;
    *) return 1 ;;
  esac
}
