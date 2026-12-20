#!/bin/zsh
# The show-off library (platforms/web/delu-demo, staged by platforms/web/demo_library.py) as the page's default
# library, served on 127.0.0.1:${PORT:-8792}: http://127.0.0.1:8792/ opens it with no ?lib= in the address.
#   scripts/web-demo.sh                 build the quick web build (as 'just web' does, once), then serve
#   SKIP_BUILD=1 scripts/web-demo.sh    only serve what target/web-dev already holds
#   LIB=delu-graph scripts/web-demo.sh  another of the build's libraries as the default
# It serves target/web-dev, the same build 'just web' serves on 8791, and writes nothing into it. Only the page
# differs: index.html is sent with one more script, demo-default.js, which sets window.DELU_LIBRARY before the
# app starts (src/web.rs reads it; ?lib=<name> still wins). When a 'just web' watcher of this checkout is running,
# the build is left to it: two builds into the same folder would trip over each other.
# The browser keeps its own copy of a library after the first visit (per port and library), edits included.
# http://127.0.0.1:8792/reset throws that copy away and opens the library as shipped again (close other tabs of it first).
# Ctrl-C stops the server.
set -e
root=${0:A:h:h}
out="$root/target/web-dev"
lib=${LIB:-delu-demo}
case "$lib" in (*[!A-Za-z0-9_-]*|'') echo "web-demo: '$lib' is not a library name" >&2; exit 2;; esac
. "$root/scripts/lib/port.sh"
port=$(require_free_port "${PORT:-8792}" web-demo) || exit 1

if [ -n "${SKIP_BUILD:-}" ]; then
  :
elif pgrep -f "$root/scripts/web-dev.sh --cycle" >/dev/null 2>&1; then
  echo "web-demo: 'just web' is watching this checkout, so its build is served as it is"
else
  "$root/scripts/web-dev.sh" --cycle
fi
[ -f "$out/libraries/$lib.qmdb" ] || { echo "web-demo: $out has no libraries/$lib.qmdb (a quick build makes it: run this without SKIP_BUILD)" >&2; exit 1; }

echo "serving $out on http://127.0.0.1:$port/ with $lib as the default library (http://127.0.0.1:$port/reset starts it again)"
echo "performance overlay: ⌘⇧P, or ⌘⌥⇧P where the browser keeps it (first press turns developer mode on)"
exec python3 - "$out" "$port" "$lib" <<'PY'
import functools, http.server, sys

out, port, lib = sys.argv[1], int(sys.argv[2]), sys.argv[3]
TAG = b'<script src="demo-default.js"></script>\n'
JS = ('window.DELU_LIBRARY = "%s"; /* scripts/web-demo.sh */\n' % lib).encode()
# /reset: the browser's saved copy of this library (src/web/persist.js keeps it in OPFS as delu-vault-<name>) is removed.
RESET = ("""<!doctype html><meta charset="utf-8"><title>Delupad demo: reset</title>
<body style="font: 14px/1.5 system-ui; margin: 48px; color: #333"><p id="s">Starting the demo library again…</p>
<script>
(async () => {
  const say = t => { document.getElementById("s").textContent = t; };
  try {
    const root = await navigator.storage.getDirectory();
    try { await root.removeEntry("delu-vault-%s", { recursive: true }); } catch (e) { if (e.name !== "NotFoundError") throw e; }
    location.replace("/");
  } catch (e) { say("Could not reset (" + e.name + "). Close the other tabs of this demo and load this page again."); }
})();
</script>
""" % lib).encode()


class Handler(http.server.SimpleHTTPRequestHandler):
    def send(self, body, kind):
        self.send_response(200)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(body)

    def own(self):
        """The two things this server answers itself; True when it did."""
        path = self.path.split("?", 1)[0].split("#", 1)[0]
        if path == "/demo-default.js":
            self.send(JS, "text/javascript")
        elif path == "/reset":
            self.send(RESET, "text/html; charset=utf-8")
        elif path in ("/", "/index.html"):
            # read on every request: target/web-dev is a link that a rebuild swaps
            html = open(out + "/index.html", "rb").read()
            head = b'<meta charset="utf-8">\n'
            self.send(html.replace(head, head + TAG, 1), "text/html; charset=utf-8")
        else:
            return False
        return True

    def do_GET(self):
        if not self.own():
            super().do_GET()

    def do_HEAD(self):
        if not self.own():
            super().do_HEAD()


http.server.ThreadingHTTPServer(("127.0.0.1", port), functools.partial(Handler, directory=out)).serve_forever()
PY
