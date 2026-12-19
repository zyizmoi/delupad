# shellcheck shell=bash
# shellcheck disable=SC2034 # sourced: the scripts that source this file read the variables it sets
# The beta download address, for the scripts that name it (beta-upload.sh, beta-ratelimit.sh).
# Its one written home for testers is the BASE_URL default in platforms/beta-host/install.sh (a
# tester pipes that file to sh, so it cannot source anything); this reads it from there instead of
# repeating it. The Worker's base path (platforms/beta-host/worker/src/host.ts, DOWNLOADS_BASE_PATH)
# is the one other copy, and scripts/test-beta-host.sh fails when it differs. Sourced by bash.

# beta_host_load: sets
#   BETA_BASE_URL     https://<host>[/<prefix>], where install.sh, SHA256SUMS and releases/ live
#   BETA_PATH_PREFIX  the path the Worker serves the downloads under: empty at the root of the host
#   BETA_INSTALL_CMD  the one-line installer a tester runs
beta_host_load() {
  local root installer rest
  root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd) || return 1
  installer=$root/platforms/beta-host/install.sh
  BETA_BASE_URL=$(sed -n 's/^BASE_URL=\${DELU_BETA_URL:-\(.*\)}$/\1/p' "$installer")
  case $BETA_BASE_URL in
    https://*[!/]) ;;
    *)
      echo "beta-host.sh: could not read an https://<host>[/<prefix>] default for BASE_URL from $installer" >&2
      return 1
      ;;
  esac
  rest=${BETA_BASE_URL#https://}
  case $rest in
    */*) BETA_PATH_PREFIX=/${rest#*/} ;;
    *) BETA_PATH_PREFIX="" ;;
  esac
  BETA_INSTALL_CMD="curl -fsSL $BETA_BASE_URL/install.sh | sh"
}
