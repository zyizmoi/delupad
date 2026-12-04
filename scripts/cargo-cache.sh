# shellcheck shell=sh
# Sourced by this repo's scripts (and exported by the justfile): a shared compile cache for every checkout.
# sccache caches compiled dependencies on disk, so a fresh git worktree reuses what another already built.
# Repo-scoped on purpose: nothing changes in ~/.cargo. Missing sccache means plain cargo, no error.
# Set RUSTC_WRAPPER yourself (even to empty) to override.
if [ -z "${RUSTC_WRAPPER+x}" ] && command -v sccache > /dev/null 2>&1; then
  export RUSTC_WRAPPER=sccache
  export SCCACHE_CACHE_SIZE=${SCCACHE_CACHE_SIZE:-30G}
fi
# Every script that sources this also makes sure the repo's git hooks are enabled (no-op once set).
[ -n "${root:-}" ] && [ -x "$root/scripts/install-hooks.sh" ] && "$root/scripts/install-hooks.sh"
true
