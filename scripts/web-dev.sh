#!/bin/zsh
# Quick web build of the Delu Pad app (release profile, no wasm-opt), served on 127.0.0.1:${PORT:-8791}.
# Ctrl-C stops the server. SKIP_BUILD=1 only serves what is already built.
#   WATCH=1 scripts/web-dev.sh   rebuild on changes (needs watchexec); an open page reloads when a build lands
# The reload poll goes into the dev copy of index.html only (target/web-dev). The release build
# (scripts/web-build.sh) and platforms/web/index.html never get it.
set -e
root=${0:A:h:h}
. "$root/scripts/cargo-cache.sh"
export PATH="$HOME/.cargo/bin:$PATH"
out="$root/target/web-dev"
port=${PORT:-8791}

# Adds the poll to the dev index.html and writes the build stamp it watches.
inject_reload() {
  python3 - "$out/index.html" <<'PY'
import sys
path = sys.argv[1]
html = open(path, encoding="utf-8").read()
snippet = """<script>/* dev reload: scripts/web-dev.sh WATCH=1 */
(() => { let seen = null;
  setInterval(async () => {
    try {
      const now = await (await fetch("build-stamp.txt", { cache: "no-store" })).text();
      if (seen !== null && now !== seen) location.reload();
      seen = now;
    } catch (e) { /* the build is writing or the server is restarting: try again */ }
  }, 1000);
})();
</script>
"""
if "dev reload:" not in html:
    html = html.replace("</body>", snippet + "</body>", 1)
open(path, "w", encoding="utf-8").write(html)
PY
  python3 -c 'import time; print(time.time_ns())' > "$out/build-stamp.txt"
}

build() {
  FAST=1 "$root/platforms/web/build.sh" "$out"
  if [ "${WATCH:-0}" = 1 ]; then inject_reload; fi
}

# The command watchexec runs on each change.
if [ "${1:-}" = --cycle ]; then
  build
  exit 0
fi

# Fail fast (or AUTO_PORT=1 picks the next free port) before the build; --cycle above never binds.
port=$("$root/scripts/port-check.sh" "$port" web-dev) || exit 1
if [ "${WATCH:-0}" = 1 ]; then
  command -v watchexec >/dev/null || { echo "watchexec is not installed: brew install watchexec" >&2; exit 127; }
fi
if [ -z "${SKIP_BUILD:-}" ]; then build; elif [ "${WATCH:-0}" = 1 ]; then inject_reload; fi

echo "serving $out on http://127.0.0.1:$port/"
if [ "${WATCH:-0}" = 1 ]; then
  start_server() {
    python3 -m http.server "$port" --bind 127.0.0.1 --directory "$out" &
    server=$!
  }
  start_server
  wexec=
  cleanup_watch() {
    if [ -n "$wexec" ]; then kill "$wexec" 2>/dev/null || true; fi
    kill "$server" 2>/dev/null || true
  }
  trap cleanup_watch EXIT
  trap 'exit 130' INT
  trap 'exit 143' TERM
  echo "watching for changes (Ctrl-C stops)"
  # --no-vcs-ignore: in a worktree under internal-worktrees/ the VCS ignore rules dropped every change, so they are off here.
  watchexec --postpone --on-busy-update=queue --debounce 500ms --no-vcs-ignore \
    -w "$root/apps" -w "$root/crates" -w "$root/vendor" -w "$root/platforms/web" \
    -w "$root/Cargo.toml" -w "$root/Cargo.lock" \
    -- "$root/scripts/web-dev.sh" --cycle &
  wexec=$!
  # Supervise: the server is a background child, so nothing noticed when it died while the watcher kept
  # rebuilding (port refused, no message). Say so loudly and start it again; stop when the watcher ends.
  restarts=0
  while kill -0 "$wexec" 2>/dev/null; do
    if ! kill -0 "$server" 2>/dev/null; then
      code=0; wait "$server" 2>/dev/null || code=$?
      restarts=$((restarts + 1))
      echo "web-dev: the HTTP server on port $port died (exit $code); restarting it (restart $restarts)" >&2
      sleep 1
      start_server
      kill -0 "$server" 2>/dev/null || echo "web-dev: the restart failed, will retry" >&2
    fi
    sleep 2
  done
  wait "$wexec" 2>/dev/null || true
  exit 0
fi
cd "$out" && exec python3 -m http.server "$port" --bind 127.0.0.1
