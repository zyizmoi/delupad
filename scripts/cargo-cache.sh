# shellcheck shell=sh
# Sourced by this repo's scripts (and exported by the justfile): a shared compile cache for every checkout, and
# low priority for every build.
# sccache caches compiled dependencies on disk, so a fresh git worktree reuses what another already built.
# Repo-scoped on purpose: nothing changes in ~/.cargo. Missing sccache means plain cargo, no error.
# Set RUSTC_WRAPPER yourself (even to empty) to override.
if [ -z "${RUSTC_WRAPPER+x}" ] && command -v sccache > /dev/null 2>&1; then
  export RUSTC_WRAPPER=sccache
  export SCCACHE_CACHE_SIZE=${SCCACHE_CACHE_SIZE:-30G}
fi

# Low priority, so the owner's interactive apps always win over a build (docs/development/build-budget.md).
# Raises this shell's niceness to DELU_NICE (default 10; 0 turns it off). Every cargo, rustc, wasm-opt and test
# process started from here inherits it. rustc runs inside the sccache server when sccache is the wrapper, and a
# server started from an interactive shell would stay at normal priority for good, so the server is started niced
# too, and a running one is niced (only ever raised, never lowered). macOS only: renice means something else elsewhere.
if [ -z "${DELU_NICED:-}" ] && [ "$(uname 2> /dev/null)" = Darwin ]; then
  delu_nice=${DELU_NICE:-10}
  delu_cur=$(ps -o ni= -p "$$" 2> /dev/null | tr -d ' ')
  case "$delu_nice:$delu_cur" in *[!0-9:-]* | :* | *:) delu_nice=0 delu_cur=0 ;; esac
  if [ "$delu_nice" -gt "$delu_cur" ]; then
    renice -n "$((delu_nice - delu_cur))" -p "$$" > /dev/null 2>&1 || true
    if [ "${RUSTC_WRAPPER:-}" = sccache ]; then
      # A server that is not running is started niced (the client forks it, so it inherits this shell's nice).
      # A running one answers "address in use" at once and is reniced below.
      sccache --start-server > /dev/null 2>&1 || true
      for delu_pid in $(pgrep -fx '(/[^ ]*/)?sccache' 2> /dev/null); do
        delu_scur=$(ps -o nice= -p "$delu_pid" 2> /dev/null | tr -d ' ')
        [ -n "$delu_scur" ] || continue
        [ "$delu_scur" -lt "$delu_nice" ] 2> /dev/null || continue
        renice -n "$((delu_nice - delu_scur))" -p "$delu_pid" > /dev/null 2>&1 || true
      done
    fi
  fi
  export DELU_NICED=1
  unset delu_nice delu_cur delu_pid delu_scur
fi

# Every script that sources this also makes sure the repo's git hooks are enabled (no-op once set).
[ -n "${root:-}" ] && [ -x "$root/scripts/install-hooks.sh" ] && "$root/scripts/install-hooks.sh"
true
