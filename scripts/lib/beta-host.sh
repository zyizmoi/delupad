# shellcheck shell=bash
# shellcheck disable=SC2034 # sourced: the scripts that source this file read the variables it sets
# The two addresses of a beta, for the scripts that name them (beta-upload.sh, beta-ratelimit.sh,
# test-beta-host.sh). Each has one written home, and this reads it from there instead of repeating it:
#   - the install host, which serves install.sh and the update feed and nothing else, in
#     platforms/beta-host/INSTALL_HOST (a placeholder until the owner names the domain);
#   - the releases address, where every release file lives, in the RELEASES_URL line of
#     platforms/beta-host/install.sh (a tester pipes that file to sh, so it cannot source anything).
# Sourced by bash.

# beta_host_load: sets
#   BETA_HOST          the install host, without a scheme
#   BETA_INSTALL_CMD   the one-line installer a tester runs
#   BETA_RELEASES_URL  https://github.com/<owner>/<repo>/releases, where the release files are
#   BETA_REPO          <owner>/<repo>, for gh
beta_host_load() {
  local root installer
  root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd) || return 1
  installer=$root/platforms/beta-host/install.sh
  BETA_HOST=$(cat "$root/platforms/beta-host/INSTALL_HOST")
  case $BETA_HOST in
    "" | *[!A-Za-z0-9.-]* | .* | *. | -*)
      echo "beta-host.sh: platforms/beta-host/INSTALL_HOST must hold one host name and nothing else (no newline, no scheme)" >&2
      return 1
      ;;
  esac
  BETA_RELEASES_URL=$(sed -n 's/^RELEASES_URL=\${DELU_BETA_URL:-\(.*\)}$/\1/p' "$installer")
  case $BETA_RELEASES_URL in
    https://github.com/*/*/releases) ;;
    *)
      echo "beta-host.sh: could not read an https://github.com/<owner>/<repo>/releases default for RELEASES_URL from $installer" >&2
      return 1
      ;;
  esac
  BETA_REPO=${BETA_RELEASES_URL#https://github.com/}
  BETA_REPO=${BETA_REPO%/releases}
  BETA_INSTALL_CMD="curl -fsSL https://$BETA_HOST/install.sh | sh"
}
