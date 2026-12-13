#!/bin/sh
# Regression check for the shared sccache server's TMPDIR (scripts/cargo-cache.sh,
# docs/development/build-queue.md).
#
#   scripts/test-sccache-tmpdir.sh        (or: just test-sccache-tmpdir)
#
# The server outlives the worktree that started it, so it must never start with a worker
# shell's TMPDIR (<worktree>/target/tmp): twice on 13 Dec 2026 a removed worktree left a
# server that failed every compile machine-wide. This check sources cargo-cache.sh in a
# throwaway shell (fake HOME, TMPDIR inside a fake worktree under this checkout) against
# stub sccache/pgrep/ps/uname binaries that log the TMPDIR of every sccache call, and
# proves:
#
#   1. Every sccache invocation cargo-cache.sh makes - the eager start, --show-stats
#      (which starts the server when none runs), a restart, the nice block's start -
#      carries the stable TMPDIR: $HOME/Library/Caches/delu-sccache/tmp on Darwin,
#      ${XDG_CACHE_HOME:-$HOME/.cache}/delu-sccache/tmp elsewhere, created if missing.
#   2. The shell and its builds keep their own TMPDIR, and SCCACHE_DIR is unchanged.
#   3. A running server whose TMPDIR is missing or inside a worktree is restarted
#      (stub pgrep/ps report no compiler running, so the idle guard passes), and its
#      replacement starts from the stable dir; a server on another existing dir outside
#      every worktree, or on the stable dir, is left alone; a stale base-dir list still
#      restarts it as before.
#   4. A resolved-path RUSTC_WRAPPER (/opt/homebrew/bin/sccache, what the justfile
#      exports) gets the same handling as the bare name.
#
# It never touches the real server: the sccache stub only logs, and the restart lock
# lands under the fake HOME. The fake worktree sits under this checkout's target/tmp so
# the under-a-worktree-root check sees it whatever TMPDIR the test itself inherited.
set -u
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root" || exit 1
mkdir -p "$root/target/tmp"
tmp=$(mktemp -d "$root/target/tmp/delu-sccache-tmpdir-test.XXXXXX") || {
  echo "test-sccache-tmpdir.sh: mktemp failed" >&2
  exit 1
}
foreign=$(mktemp -d /tmp/delu-sccache-foreign.XXXXXX) || {
  echo "test-sccache-tmpdir.sh: mktemp failed" >&2
  exit 1
}
trap 'rm -rf "$tmp" "$foreign"' 0 1 2 15

fail=0
check() {
  if [ "$2" -eq 0 ]; then
    echo "ok - $1"
  else
    echo "FAIL - $1" >&2
    fail=1
  fi
}

fakebin=$tmp/fakebin
fakehome=$tmp/home
worktmp=$tmp/worktree/target/tmp
log=$tmp/sccache.log
mkdir -p "$fakebin" "$fakehome" "$worktmp" "$tmp/cache" || exit 1

cat > "$fakebin/sccache" <<'EOF'
#!/bin/sh
printf 'TMPDIR=%s|%s\n' "${TMPDIR:-}" "$*" >> "$SCCACHE_LOG"
case " $* " in
  *" --show-stats "*) printf 'Base directories\t%s\n' "${FAKE_BASEDIRS:-}" ;;
esac
exit 0
EOF
cat > "$fakebin/pgrep" <<'EOF'
#!/bin/sh
# No compiler is ever running (deterministic idle); the server pid is the fake one.
case "$*" in
  *sccache*)
    if [ -n "${FAKE_SCCACHE_PID:-}" ]; then printf '%s\n' "$FAKE_SCCACHE_PID"; fi
    ;;
  *) exit 1 ;;
esac
exit 0
EOF
cat > "$fakebin/ps" <<'EOF'
#!/bin/sh
case "$*" in
  *"-E"*) printf 'sccache TMPDIR=%s\n' "${FAKE_SERVER_TMPDIR:-}" ;;
  *"ni="*) printf ' 0\n' ;;
  *"nice="*) printf ' 10\n' ;;
  *) printf '\n' ;;
esac
exit 0
EOF
cat > "$fakebin/uname" <<'EOF'
#!/bin/sh
printf '%s\n' "${FAKE_UNAME:-Darwin}"
EOF
chmod +x "$fakebin/sccache" "$fakebin/pgrep" "$fakebin/ps" "$fakebin/uname" || exit 1

# One sourced run. The caller sets c_* first (base_case resets them):
#   c_stable       expected server TMPDIR (also $FAKE_SERVER_TMPDIR's good value)
#   c_server_tmp   TMPDIR the stub running server carries
#   c_basedirs     base-dir list the stub server reports
#   c_expect_stop  1 when a restart (--stop-server) is expected, 0 when none is
run_case() {
  : > "$log"
  rm -rf "$c_stable"
  out=$(cd "$root" && env -i \
    PATH="$fakebin:/usr/bin:/bin" \
    HOME="$fakehome" \
    TMPDIR="$worktmp" \
    SCCACHE_DIR="$tmp/cache" \
    SCCACHE_LOG="$log" \
    FAKE_BASEDIRS="$c_basedirs" \
    FAKE_SERVER_TMPDIR="$c_server_tmp" \
    FAKE_SCCACHE_PID=999999 \
    FAKE_UNAME="$c_uname" \
    RUSTC_WRAPPER="$c_wrapper" \
    DELU_NICED="$c_niced" \
    XDG_CACHE_HOME="$c_xdg" \
    /bin/sh -c '. scripts/cargo-cache.sh; printf "AFTER_TMPDIR=%s\nAFTER_SCCACHE_DIR=%s\n" "$TMPDIR" "$SCCACHE_DIR"' 2>&1)
  rc=$?
  check "$1: sourcing cargo-cache.sh succeeds" "$rc"
  if [ "$(printf '%s\n' "$out" | grep '^AFTER_TMPDIR=')" = "AFTER_TMPDIR=$worktmp" ]; then rc=0; else rc=1; fi
  check "$1: the shell keeps its own TMPDIR" "$rc"
  if [ "$(printf '%s\n' "$out" | grep '^AFTER_SCCACHE_DIR=')" = "AFTER_SCCACHE_DIR=$tmp/cache" ]; then rc=0; else rc=1; fi
  check "$1: SCCACHE_DIR is unchanged" "$rc"
  if [ -s "$log" ]; then rc=0; else rc=1; fi
  check "$1: sccache was invoked (log: $(tr '\n' ';' < "$log"))" "$rc"
  if [ -z "$(grep -Fv "TMPDIR=$c_stable|" "$log")" ]; then rc=0; else rc=1; fi
  check "$1: every sccache call used the stable TMPDIR $c_stable (log: $(tr '\n' ';' < "$log"))" "$rc"
  if [ -d "$c_stable" ]; then rc=0; else rc=1; fi
  check "$1: the stable TMPDIR was created" "$rc"
  if grep -q -- '--stop-server' "$log"; then rc=0; else rc=1; fi
  if [ "$c_expect_stop" = 1 ]; then
    check "$1: the stale server was stopped for a restart" "$rc"
  else
    if [ "$rc" -eq 0 ]; then rc=1; else rc=0; fi
    check "$1: no restart (no --stop-server)" "$rc"
  fi
}

base_case() {
  c_uname=Darwin
  c_wrapper=sccache
  c_niced=1
  c_xdg=
  c_basedirs="$root/"
  c_stable=$fakehome/Library/Caches/delu-sccache/tmp
  c_server_tmp=$c_stable
  c_expect_stop=0
}

base_case
run_case "Darwin, server already on the stable TMPDIR"

base_case
c_server_tmp=$worktmp
c_expect_stop=1
run_case "Darwin, server on a worktree TMPDIR is restarted"

base_case
c_server_tmp=$tmp/gone/target/tmp
c_expect_stop=1
run_case "Darwin, server on a missing TMPDIR is restarted"

base_case
c_basedirs="/somewhere/else/"
c_expect_stop=1
run_case "Darwin, stale base dirs still restart the server"

base_case
c_server_tmp=$foreign
run_case "Darwin, server on a foreign existing TMPDIR is left alone"

base_case
c_niced=
run_case "Darwin, the nice block's start uses the stable TMPDIR"

base_case
c_wrapper=/fake/bin/sccache
run_case "Darwin, a resolved-path RUSTC_WRAPPER is handled like the bare name"

base_case
c_uname=Linux
c_xdg=$tmp/xdg-cache
c_stable=$tmp/xdg-cache/delu-sccache/tmp
c_server_tmp=$c_stable
run_case "Linux, XDG_CACHE_HOME holds the stable TMPDIR"

base_case
c_uname=Linux
c_stable=$fakehome/.cache/delu-sccache/tmp
c_server_tmp=$c_stable
run_case "Linux, HOME/.cache holds the stable TMPDIR when XDG_CACHE_HOME is unset"

rm -rf "$tmp" "$foreign"
trap - 0 1 2 15
if [ "$fail" -ne 0 ]; then
  echo "test-sccache-tmpdir.sh: FAIL" >&2
  exit 1
fi
echo "test-sccache-tmpdir.sh: ok"
