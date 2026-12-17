# shellcheck shell=bash
# The no-key check on shipped binaries, for the script that makes them (the Linux tarball in
# linux-build.sh, the AppImage in package-appimage.sh).

# no_keys ROOT BINARY…: fails on the dev-key reader, the personal-build marker or a dev-proxy entry
# (cargo xtask guard no-dev-keys --no-build).
no_keys() {
  local root=$1
  shift
  if [ ! -x "${CARGO_TARGET_DIR:-$root/target}/debug/xtask" ]; then
    (cd "$root" && cargo build -p xtask --locked) || return 1
  fi
  "$root/scripts/xtask.sh" guard no-dev-keys --no-build "$@"
}
