#!/usr/bin/env python3
"""Serve a web build for development with no cache at all.

QA 56 E1: `python3 -m http.server` let the browser cache index.html, delu_pad.js and the wasm,
so 127.0.0.1:8791 served an older build after a rebuild. Every response here is
`Cache-Control: no-cache, no-store, must-revalidate`; the wasm URL also carries a content hash
(platforms/web/build.sh), so a new build can never share a cache entry with an old one.

usage: scripts/web-serve.py --directory target/web-dev [--port 8791] [--bind 127.0.0.1]
"""

import argparse
import functools
import http.server
import os
import sys

CACHE = "no-cache, no-store, must-revalidate"


class Handler(http.server.SimpleHTTPRequestHandler):
    # .wasm is not in every mimetypes database; the stream compiles only with the right type.
    extensions_map = {
        **http.server.SimpleHTTPRequestHandler.extensions_map,
        ".wasm": "application/wasm",
        ".js": "text/javascript",
        ".mjs": "text/javascript",
        ".qmdb": "application/octet-stream",
    }

    def end_headers(self):
        self.send_header("Cache-Control", CACHE)
        self.send_header("X-Content-Type-Options", "nosniff")
        super().end_headers()


class Server(http.server.ThreadingHTTPServer):
    # The default is 5: when several browsers start at once on a busy machine, macOS resets every
    # connection past that before the server has taken it.
    request_queue_size = 128


def main():
    parser = argparse.ArgumentParser(description="Dev server for a Delupad web build, no cache.")
    parser.add_argument("--directory", default=".", help="the build to serve")
    parser.add_argument("--port", type=int, default=8791)
    parser.add_argument("--bind", default="127.0.0.1")
    args = parser.parse_args()
    directory = os.path.abspath(args.directory)
    if not os.path.isdir(directory):
        sys.exit(f"web-serve: no directory {directory}")
    server = Server(
        (args.bind, args.port), functools.partial(Handler, directory=directory)
    )
    print(f"web-serve: {directory} on http://{args.bind}:{args.port}/ (no cache)", flush=True)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()


if __name__ == "__main__":
    main()
