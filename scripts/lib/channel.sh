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
