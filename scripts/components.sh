#!/bin/zsh
# Build and open the design system's component gallery panel (src/gallery) on its own: no main window, no library.
# DEVTOOLS=1 builds the script driver in (for tools/harness/run.py with DELU_COMPONENTS=1).
# Only the gallery this script started last is stopped (its pid is kept in target/components.pid); the log is
# target/components.log.
set -e
cd "${0:A:h}/.."
cargo build --release -p delu-pad ${DEVTOOLS:+--features devtools}
bin="$PWD/target/release/delu-pad"
pidfile="$PWD/target/components.pid"
log="$PWD/target/components.log"
if [ -f "$pidfile" ]; then
  old=$(cat "$pidfile")
  # Stop it only when that pid is still our gallery (a reused pid belongs to someone else).
  if [ -n "$old" ] && ps -o command= -p "$old" 2>/dev/null | grep -q -F -- "$bin --components"; then
    kill "$old" 2>/dev/null || true
  fi
  rm -f "$pidfile"
fi
DELU_IN_MEMORY_SECRETS=1 "$bin" --components >"$log" 2>&1 &
print -r -- $! >"$pidfile"
echo "component gallery opened: $bin --components (pid $!, log $log)"
