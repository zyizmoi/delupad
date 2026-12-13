#!/bin/zsh
# Quick web build of the Delupad app (release profile, no wasm-opt), served on 127.0.0.1:${PORT:-8791}.
# Ctrl-C stops the server. SKIP_BUILD=1 only serves what is already built.
# The page opens the demo library by default (libraries/delu-demo.qmdb, packed by platforms/web/build.sh); ?lib=<name>
# picks another bundle the build carries (delu, delu-phone, delu-tablet, delu-graph).
# The quick build carries the Perf HUD (PERF_HUD=1); the release web build never does.
# The server (scripts/web-serve.py) sends Cache-Control: no-cache on everything, and the wasm URL
# carries a content hash (platforms/web/build.sh), so a reload never gets an older build (QA 56 E1).
#   WATCH=1 scripts/web-dev.sh   rebuild on changes (needs watchexec); an open page reloads when a build lands
# The reload poll goes into the dev copy of index.html only (target/web-dev). The release build
# (scripts/web-build.sh) and platforms/web/index.html never get it.
# target/web-dev is a symlink to the last good build (target/web-dev.d/<n>). A rebuild goes into
# target/web-dev.d/staging-<instance> and the symlink is swapped (an atomic rename) only when it succeeded, so a build
# that fails (main briefly not compiling) keeps serving the last good one. The failure is printed and written
# to build-status.txt in the served build, and the page shows it as a red banner.
# WEB_BUILD_SCRIPT=<path> replaces platforms/web/build.sh (used to test this script with a stub).
set -e
root=${0:A:h:h}
if [ "${1:-}" = "--print-proxy-port" ]; then
  print -r -- "DELU_PROXY_PORT=${DELU_PROXY_PORT:-8830}"
  print -r -- "PORT=${PORT:-8791}"
  exit 0
fi
export PATH="$HOME/.cargo/bin:$PATH"
. "$root/scripts/cargo-cache.sh"
out="$root/target/web-dev"
pool="$root/target/web-dev.d"
# Several watchers of one checkout may run at once (web-ai on another port, web-demo --cycle): each build goes into a
# staging directory of its own (keyed by an instance id its --cycle children inherit), and only the adopt and the
# swap, the two steps that touch the shared symlink and the build pool, run under a lock.
export WEB_DEV_INSTANCE=${WEB_DEV_INSTANCE:-$$}
stage="$pool/staging-$WEB_DEV_INSTANCE"
lockdir="$pool/lock.d"
build_script=${WEB_BUILD_SCRIPT:-$root/platforms/web/build.sh}
port=${PORT:-8791}

# mkdir is atomic: whoever creates the lock directory holds it. A lock whose owner pid is gone is taken over.
lock() {
  mkdir -p "$pool"
  local i=0 owner
  until mkdir "$lockdir" 2>/dev/null; do
    owner=$(cat "$lockdir/pid" 2>/dev/null || true)
    if [ -n "$owner" ] && ! kill -0 "$owner" 2>/dev/null; then rm -rf "$lockdir"; continue; fi
    i=$((i + 1))
    [ $i -gt 600 ] && { echo "web-dev: no lock after 60 s, taking it over" >&2; rm -rf "$lockdir"; continue; }
    sleep 0.1
  done
  echo $$ > "$lockdir/pid"
}
unlock() { rm -rf "$lockdir"; }

# Staging directories of instances that no longer run (their id is the pid of the script that started them).
drop_dead_staging() {
  local d id
  for d in "$pool"/staging-*(N/); do
    id=${d##*staging-}
    [ "$id" = "$WEB_DEV_INSTANCE" ] && continue
    kill -0 "$id" 2>/dev/null || rm -rf "$d"
  done
}

# A plain directory left by an older version of this script becomes the first release; then out is a symlink.
adopt_out() {
  mkdir -p "$pool"
  lock
  if [ -d "$out" ] && [ ! -L "$out" ]; then
    rm -rf "$pool/initial"
    mv "$out" "$pool/initial"
    ln -s "$pool/initial" "$out"
  fi
  unlock
}

# Points target/web-dev at a finished build, atomically (rename over the old symlink), and drops old builds.
swap_in() {
  lock
  local rel="$pool/$(python3 -c 'import time; print(time.time_ns())')"
  mv "$stage" "$rel"
  ln -s "$rel" "$out.tmp"
  python3 -c 'import os,sys; os.replace(sys.argv[1], sys.argv[2])' "$out.tmp" "$out"
  # keep the new build and the one before it
  local rels; rels=("$pool"/(initial|[0-9]*)(N/om))
  [ ${#rels} -gt 3 ] && rm -rf "${rels[4,-1]}"
  unlock
  return 0
}

# Adds the poll to the dev index.html (in the directory given) and writes the build stamp it watches.
inject_reload() {
  python3 - "$1" <<'PY'
import sys
dev = sys.argv[1]
path = dev + "/index.html"
html = open(path, encoding="utf-8").read()
# A file of its own, not an inline script: the page's CSP allows only hashed inline scripts.
js = """/* dev reload: scripts/web-dev.sh WATCH=1 */
(() => { let seen = null;
  const bar = document.createElement("div");
  bar.style.cssText = "display:none;position:fixed;z-index:99999;left:0;right:0;top:0;margin:0;padding:0;" +
    "background:#b00020;color:#fff;font:12px/20px monospace";
  const strip = document.createElement("div");
  strip.style.cssText = "display:flex;align-items:center;gap:8px;height:28px;padding:0 8px;box-sizing:border-box";
  const msg = document.createElement("span");
  msg.style.cssText = "flex:1;min-width:0;overflow:hidden;white-space:nowrap;text-overflow:ellipsis";
  const mk = (t, title) => { const b = document.createElement("button"); b.textContent = t; b.title = title;
    b.style.cssText = "flex:none;height:20px;padding:0 6px;border:1px solid #fff8;border-radius:3px;" +
      "background:transparent;color:#fff;font:inherit;cursor:pointer"; return b; };
  const tog = mk("log", "show or hide the build log"), x = mk("\u00d7", "dismiss until the next failed build");
  const log = document.createElement("pre");
  log.style.cssText = "display:none;margin:0;padding:6px 12px;max-height:40vh;overflow:auto;" +
    "background:#8a0019;white-space:pre-wrap";
  strip.append(msg, tog, x); bar.append(strip, log);
  document.documentElement.appendChild(bar);
  // The banner never takes focus or a key: a click on it must not pull focus off the page's canvas (the
  // mousedown default is what moves focus), and the page is never reloaded while someone is typing.
  bar.addEventListener("mousedown", (e) => e.preventDefault());
  let lastKey = 0;
  addEventListener("keydown", () => { lastKey = Date.now(); }, { capture: true, passive: true });
  let text = "", dismissed = "";
  const paint = () => { bar.style.display = text && text !== dismissed ? "block" : "none"; };
  tog.onclick = () => { log.style.display = log.style.display === "none" ? "block" : "none"; };
  x.onclick = () => { dismissed = text; paint(); };
  setInterval(async () => {
    try {
      const st = await fetch("build-status.txt", { cache: "no-store" });
      text = st.ok ? await st.text() : "";
      msg.textContent = text.split(String.fromCharCode(10))[0];
      log.textContent = text;
      paint();
    } catch (e) { /* ignore */ }
    try {
      const now = await (await fetch("build-stamp.txt", { cache: "no-store" })).text();
      if (seen !== null && now !== seen) {
        // a key in the last 2 s: wait for the next poll, so a reload never eats a shortcut mid-press
        if (Date.now() - lastKey < 2000) return;
        location.reload();
      }
      seen = now;
    } catch (e) { /* the build is writing or the server is restarting: try again */ }
  }, 1000);
})();
"""
tag = '<script src="dev-reload.js"></script>\n'
if "dev-reload.js" not in html:
    open(dev + "/dev-reload.js", "w", encoding="utf-8").write(js)
    html = html.replace("</body>", tag + "</body>", 1)
    open(path, "w", encoding="utf-8").write(html)
PY
  python3 -c 'import time; print(time.time_ns())' > "$1/build-stamp.txt"
}

# Builds into the staging directory and swaps it in only on success. On failure the last good build stays,
# the error is printed loudly and written to build-status.txt (shown by the dev page), and this returns 1.
build() {
  adopt_out
  drop_dead_staging
  rm -rf "$stage"
  local log="$pool/build-$WEB_DEV_INSTANCE.log" rc
  # PERF_HUD: every quick web build is a dev build and carries the Perf HUD (platforms/web/build.sh
  # adds the feature only for FAST builds that ask). CI's FAST build never sets it.
  FAST=1 PERF_HUD=1 UPDATER=1 "$build_script" "$stage" 2>&1 | tee "$log"
  rc=${pipestatus[1]}
  if [ "$rc" -eq 0 ] && [ -f "$stage/delu_pad.js" ] && [ -f "$stage/delu_pad_bg.wasm" ]; then
    if [ "${WATCH:-0}" = 1 ]; then inject_reload "$stage"; fi
    swap_in
    return 0
  fi
  {
    echo "web-dev: BUILD FAILED (exit $rc) for $(git -C "$root" rev-parse --short HEAD 2>/dev/null || echo unknown) at $(date '+%H:%M:%S'). Still serving the last good build."
    tail -n 40 "$log"
  } > "$pool/status-$WEB_DEV_INSTANCE.txt"
  printf '\n!!!!! %s\n' "$(head -n 1 "$pool/status-$WEB_DEV_INSTANCE.txt")" >&2
  if [ -d "$out" ]; then cp "$pool/status-$WEB_DEV_INSTANCE.txt" "$out/build-status.txt" 2>/dev/null || true; fi
  rm -rf "$stage"
  return 1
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
if [ -z "${SKIP_BUILD:-}" ]; then build; elif [ "${WATCH:-0}" = 1 ]; then adopt_out; inject_reload "$out"; fi

echo "serving $out on http://127.0.0.1:$port/"
echo "performance overlay: ⌘⇧P, or ⌘⌥⇧P where the browser keeps it (first press turns developer mode on)"
if [ "${WATCH:-0}" = 1 ]; then
  start_server() {
    python3 "$root/scripts/web-serve.py" --directory "$out" --port "$port" --bind 127.0.0.1 &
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
exec python3 "$root/scripts/web-serve.py" --directory "$out" --port "$port" --bind 127.0.0.1
